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

Page ordering is a total order for the displayed dataset: the requested sort is
followed by any safely discovered primary/unique key and then by every returned
column as a final tie-break. The connector builds the terms from result-column
positions, so a view without key metadata (or with duplicate aliases) is still
safe. Exact duplicate displayed rows may be interchangeable, but distinct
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

### 4. Identifiers are quoted; filter values are bound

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

### Costs and limits

- `COUNT(*)` and sorting/filtering can still be expensive for an unindexed large
  table; the database, not the UI, determines query latency. An index or a
  future query plan/loading indicator may be added in a later ticket.
- Offset pagination is simple and adequate for this bounded v1 surface, but very
  deep pages can become slower than keyset pagination.
- The current UI intentionally does not edit cells; KES-6 can extend the cell
  contract and interaction model after this read-only path is validated.

## Verification

`src-tauri/tests/data_grid_sqlite.rs` seeds 100,005 rows and verifies that the
connector reports the full count while materializing only the requested page. It
also covers sorting, literal filtering, last-page clamping, quoted identifiers,
views, and a tied-sort view regression that verifies two pages are complete and
non-overlapping. An optional live MySQL/MariaDB test covers the equivalent SQL
path when `KESTREL_TEST_MYSQL_URL` is configured. The Svelte grid is validated by
the project's TypeScript/Svelte and production build checks.
