# ADR-006: Bounded server pagination and virtualized data grid

- **Status:** Accepted
- **Date:** 2026-09-25
- **Ticket:** KES-5, KES-24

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
name, offset, limit, optional sort, and a list of typed column filters. It first
counts the rows matching the filters and then runs a `SELECT` with `LIMIT` and
`OFFSET`. The response contains:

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
escaping (doubling the quote character inside the name), never the requested
sort/filter name. Names are deliberately **not** filtered by shape: a real column
called `foo:1`, `a b`, `select`, `a"b`, `ñandú` or a view column built from an
unaliased expression is a legal identifier that the engine resolves, and
doubling the quote character inside the name is what keeps a hostile stored name
inert: the name reaches SQL as one quoted identifier, never as interpolated SQL.
Verified live on SQLite 3, MySQL 8.4.11 and MariaDB 11.4.13.

Two reported names are not safe to quote into a bytewise term for their own
position, and both are facts about the engine rather than guesses about the name:

- an empty name (`SELECT '' AS ""` is legal in SQLite) — an empty quoted
  identifier is a syntax error in MySQL/MariaDB, and it references nothing in
  SQLite either;
- a name the metadata reports **more than once** — MySQL/MariaDB resolve a quoted
  reference to it to the *first* match rather than refusing it as ambiguous
  (`ORDER BY \`x\`` over `SELECT 1 AS x, 2 AS x` succeeds and orders by the `1`;
  verified live on MySQL 8.4.11 and MariaDB 11.4.13), so a bytewise term built for
  a later occurrence would silently compare the first column's bytes.

Those positions keep the logical term instead of failing the page query, which is
the conservative choice: the page is correct whether the engine resolves the
duplicated reference to one of its occurrences or rejects it outright. A
duplicated name is not reachable from `SELECT *` on MySQL/MariaDB (the engine
refuses to create a view with duplicate column names, `ERROR 1060`), and SQLite
renames a view's duplicate to `name:1`, which is a real, addressable result name
— that is exactly what keeps a *genuine* column called `foo:1` from being
mistaken for the disambiguation label and dropped from the tie-break. Because
neither engine refuses the reference today, the skip is a defensive choice rather
than a forced one, and `tests/data_grid_mysql_ordering_facts.rs` is the canary
that reports the day one starts refusing it.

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
refs. It tracks two control sets plus the filter box's own text:

- `draft` is what the toolbar offers, in normalized form: `buildPageRequest`
  turns exactly that into the backend request.
- `applied` is the control set that produced the page currently on screen, and
  the only thing the footer, page counter and row range describe.
- `filterInput` is the raw text of the filter box. It is the user's own text:
  typing and **Clear** write it, and so does a failed request — but only when
  that request is the one that changed the filter.

A request transition is therefore atomic: `requestStarted` marks the pending
target, `requestSucceeded` commits the controls, the page and the clamped page
number together, and `requestFailed` keeps the displayed rows, drops the pending
target and rolls the draft back to the applied request. So a failed sort,
filter-column, filter or page-size change cannot leave a control or the footer
describing a request the backend did not serve; the error banner with **Retry**
is the recovery path. A failed first request has no rollback target, so its draft
and filter box are kept and the error is simply reported.

The filter box follows one rule, derived from the request that actually failed:

- the request asked for a **different filter** than the rows on screen are
  filtered by — including "no filter", when the user cleared the box — so the box
  is restored to the applied text. A blank box above still-filtered rows is the
  inconsistency this prevents;
- the request carried the **applied filter unchanged** (a sort, page-size or page
  change while a filter is active), so the box is left exactly as the user left
  it, including text that was typed but not yet sent. The 300 ms debounce is
  re-armed on typing and only cancelled by **Clear** or a new commit, so an
  unrelated request can neither swallow nor resurrect a pending keystroke.

The committed filter is always the normalized text, so the applied filter is
*exactly* what the backend received: an all-whitespace filter matches nothing, is
never sent, is committed as "no filter", and shows no **Clear** control. Re-entering
text that normalizes to the committed filter is a no-op instead of a redundant
request.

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
limits, offsets outside the supported range, and filter values longer than 1,024
characters. This keeps the command bounded even if called outside the UI.

### 5b. Typed column filters (KES-24)

`TablePageRequest.filters` is a list of `ColumnFilter { column, operator, value }`.
The list is combined with `AND`; an empty list (or an omitted `filters` key) is
an unfiltered page, which is the backward-compatible default. The serialized
operator literals — `eq`, `notEq`, `contains`, `startsWith`, `gt`, `gte`, `lt`,
`lte`, `isNull`, `isNotNull` — are the IPC contract and are pinned by a unit test.
`value` may be omitted; the null operators take none.

Validation is server-side, per the target's own columns, before any SQL is built:

- the list holds at most `MAX_TABLE_FILTERS` (5) entries;
- each column names an actual column of the table/view, and its value is at most
  `MAX_TABLE_FILTER_CHARS` (1,024) characters;
- the operator is available for the column's family. `contains`/`startsWith`
  (`LIKE`) are text-only, the ordering operators (`gt`/`gte`/`lt`/`lte`) are
  refused on text, and `isNull`/`isNotNull` are valid for any type and ignore a
  supplied value rather than failing on a stale one.

The family of a declared type comes from one shared classifier
(`src-tauri/src/db/type_family.rs`, `ColumnFamily`), so a column cannot be a
number for a write and text for a filter. A filter value is parsed against its
column's family and bound as that type; a value that does not fit is a readable
error (`'abc' is not a valid integer for column 'id'`) rather than a filter that
silently matches nothing. `LIKE` values share one escape pass
(`escaped_like`), so `%`, `_` and the escape character `!` stay literal in both
the contains and the starts-with pattern.

One builder produces the `WHERE` clause and its bound values, and that same
clause feeds both the `COUNT` and the page query, so the two agree on what
"filtered" means and their placeholder order cannot drift. Identifiers are
quoted with the engine's own rules; only values are bound.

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
- A failed toolbar change cannot desynchronize the controls from the rows, and
  neither a failed request nor a pending debounce can swallow the filter text the
  user is typing.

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
- A result column the engine reports with an empty name, or the same name more
  than once, keeps its logical term only, so those specific positions do not get
  the bytewise refinement. Both are engine-level facts, and neither is reachable
  in normal use (see §1).
- ~~The current UI intentionally does not edit cells; KES-6 can extend the cell
  contract and interaction model after this read-only path is validated.~~
  **Superseded by KES-6**, which shipped inline cell editing on this grid:
  INSERT, UPDATE and DELETE anchored to the row's key (or, for a keyless table,
  the whole row once proven unique), with the anchoring and comparison rule in
  `src-tauri/src/db/write.rs` and the write lifecycle in
  `src/lib/rowEditing.ts`. The read-only path described here is unchanged
  underneath it — a write re-reads the page rather than patching a row.

## Verification

`src-tauri/tests/data_grid_sqlite.rs` seeds 100,005 rows and verifies that the
connector reports the full count while materializing only the requested page. It
also covers sorting, literal filtering, last-page clamping, quoted identifiers,
views, and a tied-sort view regression that verifies two pages are complete and
non-overlapping. Four further regressions cover the bytewise tie-break: a `NOCASE`
view whose values only differ by case is split reproducibly across two pages (and
the descending sort mirrors the ascending one); columns with an embedded quote or
a space in their name order and page without failing; a **real** column called
`foo:1` keeps its tie-break next to SQLite's own `name:1` disambiguation labels,
which is the regression that a shape-based skip of `:N` names broke; and a view
that exposes the same `NOCASE` column twice, plus a unicode name with a space, a
reserved word and an injection-shaped name, pages and stays ordered while the
table it names still exists afterwards. A final assertion checks that an
extreme-value page serializes with exact integer and real strings. The
`TableCell` unit tests pin the JSON contract itself, including
`i64::MIN`/`MAX`, 2^53 + 1, `NaN`, `Infinity` and `-Infinity`.

The bytewise-name rules are also verified as *guards*, not just as passing tests:
restoring the old skip rules makes `foo:1` (SQLite) and `a b` (MySQL/MariaDB) fail
their page-split assertions.

KES-24 generalizes the single contains filter to the typed list of §5b. The
builder is unit tested in `db/connector.rs` for the AND combination and bind
order, the operator set per family, the null operators ignoring their value, the
count and value-length limits, date-value validation, and the JSON literals; the
`ColumnFamily` classifier has its own unit tests. `data_grid_sqlite.rs` adds an
integration test that ANDs a text contains, an integer comparison and an
`isNull`, checks that a bounded page still reports the full filtered count, and
that reordering two filters of different families yields the same rows (a
misaligned bind would swap an integer and a string). A second test pins the
per-column operator and value errors. The KES-5 filter assertions in that file
were rewritten around the new API and still assert the same behavior (literal
wildcards, injection-shaped values and identifiers, quoted odd names).

`src-tauri/tests/data_grid_mysql_live.rs` covers the equivalent SQL path when
`KESTREL_TEST_MYSQL_URL` is configured: a case-insensitive column, a PAD SPACE
case, a view whose column is an unaliased expression, and one single-column view
per odd name (space, reserved word, `id + 0`, unicode, embedded backtick and an
injection-shaped name), each asserting a reproducible two-page split. Those tests
carry `#[ignore]`: a plain `cargo test` reports them as ignored rather than
passing them against no server. Verified 2026-10-03 against MySQL 8.4.11 and
MariaDB 11.4.13; on each engine the whole live suite (`connector_mysql_live`,
`schema_mysql_live`, `data_grid_mysql_live`, `data_grid_mysql_ordering_facts`,
`row_editing_mysql_live`) passes 14/14 with `-- --ignored`. The containers and
the exact DSN are in [ADR-002](./adr-002-connectors.md) §4.

`src-tauri/tests/data_grid_mysql_ordering_facts.rs` pins the engine facts the
ORDER BY builder rests on instead of exercising the connector: the PAD SPACE
collation, the `ERROR 1060` refusal to build a duplicate result name, and that a
quoted reference to a name the metadata reports twice still succeeds in `ORDER BY`.
That last assertion is the canary for §1's duplicated-name skip — it is the test
that says so if an engine ever starts refusing the reference, and the point at
which the skip can be revisited as more than a defensive choice.

`src/lib/gridState.test.ts` (`npm test`) covers the frontend transitions with no
browser: the page count derives from the loaded page limit; a failed sort,
filter-column, filter or page-size change keeps the rows, the page count and the
applied controls; a failed clear-filter restores the applied text above still
filtered rows; a debounce pending when another control changes keeps the unsent
text, whether that request succeeds or fails; a whitespace-only filter is
committed and applied as *no* filter with no stale **Clear**; and a
filter-column failure keeps the box while a filter-text failure restores it. The
Svelte grid itself is validated by the project's TypeScript/Svelte and production
build checks.
