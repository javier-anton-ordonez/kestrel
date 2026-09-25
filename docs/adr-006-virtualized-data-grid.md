# ADR-006: Bounded server pagination and virtualized data grid

- **Status:** Accepted
- **Date:** 2026-09-25
- **Ticket:** KES-5

## Context

A database table can contain more than 100,000 rows. Loading all rows through the
Tauri IPC bridge would allocate an unbounded response and make the webview perform
an unbounded amount of work. Sorting, literal filtering, and pagination also need
consistent behavior across the SQL engines supported by the v1 connector layer.

The existing connector decision is intentionally synchronous (`rusqlite` and
`mysql`) so that Kestrel does not add a second async database runtime merely for
one feature. The UI must nevertheless remain responsive while a query is running.

## Decision

### 1. The backend returns one bounded page

`Connector::table_page` receives a `TablePageRequest` containing the table/view
name, offset, limit, optional sort, and optional contains filter. It first counts
the rows matching the filter and then runs a `SELECT` with `LIMIT` and `OFFSET`.
The response contains:

- the ordered column names;
- at most `MAX_TABLE_PAGE_SIZE` (1,000) rows;
- the total filtered row count; and
- the actual clamped page offset.

The frontend defaults to 500 rows and exposes 100, 500, or 1,000 rows per page.
A stale page request is clamped to the final available page after the count. The
count is intentionally separate from the page so the UI can show the full result
size without transferring all rows.

The frontend derives the page count from `page.limit` — the limit that actually
produced the rows on screen — never from a page size the user has picked but not
yet loaded.

Page ordering is a total order for the displayed dataset, in two layers.

The **logical** layer is the requested sort, then any safely discovered
primary/unique key, then every remaining returned column as a final tie-break.
The connector builds those terms from result-column *positions* (`1`, `2`, …),
so a view without key metadata, or one that exposes the same alias twice, is
still safe and no untrusted name can become an ORDER BY fragment.

The **bytewise** layer is one term per returned column, appended after the
logical terms. A logical comparison uses the column's collation, and a
case-insensitive or accent-insensitive collation (SQLite `NOCASE`, MySQL/MariaDB
`utf8mb4_*_ci`) — or a PAD SPACE collation, which ignores trailing spaces —
considers visibly different values *equal*. The page can then order those rows
arbitrarily, and offset pagination can show one of them on two different pages.
Each bytewise term compares the value's raw bytes with `CAST("column" AS BLOB)`
(SQLite) or ``CAST(`column` AS BINARY)`` (MySQL/MariaDB), which drops the column
collation. The requested sort's own direction is kept on its bytewise term, so a
descending sort stays the mirror image of the ascending one.

The bytewise term quotes the name the engine itself reported in the result
metadata of a `SELECT * ... LIMIT 0` probe, with the engine's own quote
escaping, never the requested sort/filter name. A reported name that no
identifier expression can address is skipped, and its logical term still orders
the position:

- an empty name (`SELECT '' AS ""` is legal in SQLite) — an empty quoted
  identifier is a syntax error in MySQL/MariaDB;
- a duplicated alias: SQLite appends `:1`, `:2`, … to disambiguate duplicate
  result names (that suffix is a display label, not an identifier), and
  MySQL/MariaDB report the same name twice and reject a reference to it as
  ambiguous; and
- a name that is not a plain identifier, on MySQL/MariaDB only. A view can expose
  an unaliased expression, which the engine reports as the expression text
  (`id + 0`) and which no identifier expression can reference — ``ORDER BY
  `id + 0` `` is an unknown-column error. SQLite keeps such a name, because its
  legacy double-quoted-string fallback degrades an unresolvable name to an inert
  string literal rather than failing the query.

Exact duplicate displayed rows may still be interchangeable, but distinct
observable rows cannot drift between offset pages when the underlying dataset is
stable.

### 2. Blocking drivers run on Tauri's blocking pool

The `get_table_page` Tauri command is `async`, opens the connector and performs the
count/page query inside `tauri::async_runtime::spawn_blocking`. The command does
not run `rusqlite` or `mysql` work on the UI-facing executor. This keeps the
existing synchronous connector choice and avoids adding a new database crate or
runtime dependency in v1. A future connector implementation may use a native
async driver, but it is not needed for this ticket.

### 3. The grid virtualizes the bounded page

The implementation stays in the existing Tauri 2 webview + Svelte frontend; this
ticket does not introduce or close a UI toolkit choice. `DataGrid.svelte` uses fixed
30px row heights. The scroll viewport calculates the
first and last visible row and mounts only those rows plus eight rows of overscan
on each side. The page remains the data boundary; virtualization controls DOM
mounting rather than making an unbounded request safe by itself.

The grid provides:

- click-to-sort ascending/descending/unsorted column headers;
- a debounced (300ms) case-insensitive literal `contains` filter;
- page-size and previous/next page controls; and
- request-version protection so a slow response cannot overwrite a newer request;
  and a separate requested/loaded page state so a failed navigation keeps the
  displayed rows and footer page indicator on the last successful page.

NULL cells and BLOB cells are rendered as explicit placeholders. BLOBs cross the
IPC boundary as byte length only, avoiding a second copy of arbitrary binary data.
A non-finite real is shown as data (`NaN`, `Infinity`, `-Infinity`), styled
distinctly from both NULL and a finite value.

### 3b. The grid state separates the draft controls from the applied request

The request/controls state machine lives in `src/lib/gridState.ts` as pure
functions, so the transitions are unit tested without a browser (`npm test`,
Node's built-in test runner) and `DataGrid.svelte` only owns the DOM and scroll
refs. It tracks two control sets:

- `draft` is what the toolbar shows — the user's current choice.
- `applied` is the control set that produced the page currently on screen, and
  the only thing the footer, page counter and row range describe.

A request transition is therefore atomic: `requestStarted` marks the pending
target, `requestSucceeded` commits the controls, the page and the clamped page
number together, and `requestFailed` keeps the displayed rows, drops the pending
target and rolls the draft back to the applied request. So a failed sort,
filter-column, filter or page-size change cannot leave a control or the footer
describing a request the backend did not serve; the error banner with **Retry**
is the recovery path. The filter box's raw text follows the same rule for the
filter it carried, and a failed first request has no rollback target, so its
draft is kept.

### 4. Numeric cells cross the IPC bridge as exact strings

A `TableCell` keeps its ergonomic Rust payloads (`Integer(i64)`, `Real(f64)`), but
serializes the numeric content as a string, because a JavaScript number is an
IEEE-754 double: it cannot represent every `i64` (anything above 2^53 - 1 is
already rounded) and cannot represent `NaN`/`Infinity` at all.

- `{"type":"integer","value":"9007199254740993"}` — the exact base-10 decimal, so
  a 64-bit key shows every digit in the grid.
- `{"type":"real","value":"0.1"}` — the shortest decimal that round-trips
  through `Number(text)`, or one of the explicit tokens `NaN`, `Infinity`,
  `-Infinity`. `serde_json` refuses to serialize a non-finite `f64` as a JSON
  number, so one such cell would otherwise fail the whole page response; the
  spelling makes it predictable instead.

Deserialization still accepts the previous numeric form, so a response written by
an older backend still parses. The frontend types match the string payloads and
render them directly, never through `Number()`.

### 5. Identifiers are quoted; filter values are bound

SQL identifiers cannot be supplied as bind parameters. SQLite uses escaped double
quotes and MySQL/MariaDB use escaped backticks. Table and column names are therefore
quoted as single identifiers rather than interpolated as SQL fragments. Filter
values are passed through prepared-statement parameters. LIKE metacharacters
`%`, `_`, and the escape character `!` are escaped so a filter is literal user
input, not an accidental wildcard query.

The request validator rejects empty/NUL-containing identifiers, zero or oversized
limits, offsets outside the supported range, and filters longer than 1,024
characters. This keeps the command bounded even if called outside the UI.

## Consequences

### Positive

- Opening a very large table transfers only one small page and remains responsive.
- Sorting, filtering, and pagination happen in the database and share the same
  page contract across SQLite and MySQL/MariaDB.
- The synchronous driver decision remains compatible with the current Tauri
  runtime and requires no new dependency.
- The DOM stays small while scrolling within a page.
- Paginating a case-insensitive or PAD SPACE column no longer depends on the
  storage engine's tie order.
- Large integers and non-finite reals are displayed exactly instead of being
  rounded or failing the response.
- A failed toolbar change cannot desynchronize the controls from the rows.

### Costs and limits

- `COUNT(*)` and sorting/filtering can still be expensive for an unindexed large
  table; the database, not the UI, determines query latency. An index or a
  future query plan/loading indicator may be added in a later ticket.
- Offset pagination is simple and adequate for this bounded v1 surface, but very
  deep pages can become slower than keyset pagination.
- The ORDER BY carries up to one logical and one bytewise term per returned
  column, so a table with many wide columns has a longer sort key. This does not
  change whether an index can satisfy the ORDER BY (the logical terms already
  span every column), and no CAST prevents an index-only plan for the same
  reason.
- A MySQL/MariaDB result column whose reported name is not a plain identifier
  (a duplicated alias, or an unaliased view expression) keeps its logical term
  only, so those specific positions do not get the bytewise refinement.
- The current UI intentionally does not edit cells; KES-6 can extend the cell
  contract and interaction model after this read-only path is validated.

## Verification

`src-tauri/tests/data_grid_sqlite.rs` seeds 100,005 rows and verifies that the
connector reports the full count while materializing only the requested page. It
also covers sorting, literal filtering, last-page clamping, quoted identifiers,
views, and a tied-sort view regression that verifies two pages are complete and
non-overlapping. Two further regressions cover the bytewise tie-break: a
`NOCASE` view whose values only differ by case is split reproducibly across two
pages (and the descending sort mirrors the ascending one), and columns with an
embedded quote or a space in their name order and page without failing. A third
asserts that an extreme-value page serializes with exact integer and real
strings. The `TableCell` unit tests pin the JSON contract itself, including
`i64::MIN`/`MAX`, 2^53 + 1, `NaN`, `Infinity` and `-Infinity`.

`src-tauri/tests/data_grid_mysql_live.rs` covers the equivalent SQL path when
`KESTREL_TEST_MYSQL_URL` is configured, including a case-insensitive column and a
PAD SPACE case; it reports SKIP and passes without a live server.

`src/lib/gridState.test.ts` (`npm test`) covers the frontend transitions with no
browser: the page count derives from the loaded page limit, and a failed sort,
filter-column, filter or page-size change keeps the rows, the page count and the
applied controls. The Svelte grid itself is validated by the project's
TypeScript/Svelte and production build checks.
