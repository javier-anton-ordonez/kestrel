/**
 * The Data workspace's object tree as pure state: which objects are expanded,
 * what the grid is ordered by, and the flat list of rows both surfaces render.
 *
 * `treeRows` is the whole tree already resolved — expansion, order, key and
 * references of every column — so a component renders rows and asks this module
 * what they mean, instead of deciding in a template whether a row is expanded
 * or sorted. The order cycle lives here too because the column click in the tree
 * and the header click in the grid are the same cycle over the same state: two
 * copies of it would let the two surfaces disagree about the current order.
 */
import type { SchemaColumn, SchemaObject, SchemaObjectKind } from "./types";

/** Whether a column is a primary key, a foreign key, or neither. */
export type ColumnKey = "primary" | "foreign" | null;

/** How one column's row shows the order the grid is in. */
export type SortDirection = "ascending" | "descending" | "none";

/** Which objects of the tree are expanded, by object name. */
export type Expanded = Readonly<Record<string, boolean>>;

/** The order the grid shows: one column and a direction, or no order at all. */
export interface TreeSort {
  column: string | null;
  ascending: boolean;
}

export const NO_SORT: TreeSort = { column: null, ascending: true };

export interface SchemaObjectRow {
  kind: "object";
  name: string;
  objectKind: SchemaObjectKind;
  columnCount: number;
  expanded: boolean;
  selected: boolean;
}

export interface SchemaColumnRow {
  kind: "column";
  table: string;
  name: string;
  dataType: string;
  nullable: boolean;
  /** Small data-type mark for a column that is not a key. */
  glyph: string;
  key: ColumnKey;
  /** `table.column` of every foreign key this column carries. */
  references: string[];
  /** The order only marks the selected table, the one the grid is showing. */
  sort: SortDirection;
  filtered: boolean;
}

export type SchemaTreeRow = SchemaObjectRow | SchemaColumnRow;

export interface TreeView {
  expanded: Expanded;
  /** Name of the object whose rows the grid is showing. */
  selectedTable: string | null;
  sort: TreeSort;
  /** Column the grid's filter is set to, or null when the grid has no filter. */
  filterColumn: string | null;
}

/**
 * Expand a collapsed object, collapse an expanded one. Expansion is remembered
 * per name, so switching the grid to another table does not close the trees.
 */
export function toggleExpanded(expanded: Expanded, name: string): Expanded {
  return { ...expanded, [name]: expanded[name] !== true };
}

/** Tables and views by name, whatever order the introspection reported. */
export function sortObjects(objects: readonly SchemaObject[]): SchemaObject[] {
  return [...objects].sort((left, right) => left.name.localeCompare(right.name));
}

/**
 * The order one click on `column` asks for: ascending, then descending, then no
 * order at all. Clicking a different column always starts ascending.
 */
export function nextSort(current: TreeSort, column: string): TreeSort {
  if (current.column !== column) return { column, ascending: true };
  return current.ascending ? { column, ascending: false } : NO_SORT;
}

/** What a column's row shows about the order, without the template comparing. */
export function sortDirectionOf(sort: TreeSort, column: string): SortDirection {
  if (sort.column !== column) return "none";
  return sort.ascending ? "ascending" : "descending";
}

/**
 * The mark a column row carries: the arrow of the order it is in, and a pair of
 * opposed arrows on a column that is not sorted, which says "click to order".
 */
export function sortGlyph(direction: SortDirection): string {
  if (direction === "ascending") return "↑";
  return direction === "descending" ? "↓" : "↕";
}

/** A column that is both keys is reported as the primary one. */
export function columnKey(object: SchemaObject, column: SchemaColumn): ColumnKey {
  if (object.primaryKey.includes(column.name)) return "primary";
  if (object.foreignKeys.some((fk) => fk.column === column.name)) return "foreign";
  return null;
}

/** What a foreign key points at, as the `table.column` its tooltip shows. */
export function foreignTargets(object: SchemaObject, column: SchemaColumn): string[] {
  return object.foreignKeys
    .filter((fk) => fk.column === column.name)
    .map((fk) => `${fk.referencedTable}.${fk.referencedColumn}`);
}

/** Small data-type glyph ("A" text, "123" numeric, "#" other) — spec §15. */
export function typeGlyph(dataType: string): string {
  const type = dataType.toLowerCase();
  if (/int|num|dec|real|float/.test(type)) return "123";
  if (/char|text|str|clob/.test(type)) return "A";
  return "#";
}

/**
 * The whole tree flattened into the rows a single list renders: one row per
 * object, and after each expanded object its columns in the order the schema
 * reports them.
 */
export function treeRows(
  objects: readonly SchemaObject[],
  view: TreeView,
): SchemaTreeRow[] {
  const rows: SchemaTreeRow[] = [];
  for (const object of sortObjects(objects)) {
    const selected = view.selectedTable === object.name;
    const expanded = view.expanded[object.name] === true;
    rows.push({
      kind: "object",
      name: object.name,
      objectKind: object.kind,
      columnCount: object.columns.length,
      expanded,
      selected,
    });
    if (!expanded) continue;
    for (const column of object.columns) {
      rows.push({
        kind: "column",
        table: object.name,
        name: column.name,
        dataType: column.dataType,
        nullable: column.nullable,
        glyph: typeGlyph(column.dataType),
        key: columnKey(object, column),
        references: foreignTargets(object, column),
        sort: selected ? sortDirectionOf(view.sort, column.name) : "none",
        filtered: selected && view.filterColumn === column.name,
      });
    }
  }
  return rows;
}
