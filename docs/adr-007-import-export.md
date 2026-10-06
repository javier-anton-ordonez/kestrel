# ADR-007 — Import/Export CSV/JSON (KES-10)

- **Fecha:** 2026-10-05
- **Estado:** Aceptado (ticket KES-10, rama `feat/kes-10-import-export`)
- **Decisor:** desarrollador
- **Relacionado:** [ADR-002](./adr-002-connectors.md) (conectores v1, `Connector` sync), [ADR-006](./adr-006-virtualized-data-grid.md) (`TableCell` y página acotada), KES-9 (precedente `queries/` para la ruta que decide el backend)

## Contexto

KES-10 añade dos direcciones de archivo al producto:

- **Exportar** (C1/C2): lo que la rejilla muestra en pantalla — página con filtro y
  orden aplicados — o el resultado de una consulta, y también una tabla entera,
  a CSV y a JSON.
- **Importar** (C3): un CSV/JSON elegido por el usuario, con mapeo explícito de
  columnas, con feedback de filas importadas, errores y ruta del archivo (C4),
  y con el escapado CSV de C5 (NULL, coma, comilla doble, comilla simple,
  salto de línea y `\r\n`) correcto en escritura **y** lectura.

Restricciones del ticket: solo `src-tauri/**`/`docs/**`/`Cargo.toml` en esta
tanda (la UI viene en otra), stack cerrado (Tauri 2 + Svelte/TS, conectores
`rusqlite`/`mysql`/`redis`), sin diálogo de ficheros nativo (no hay plugin).

## Decisiones

### 1. Un solo escritor CSV para las dos rutas de exportación

Todo byte CSV de KES-10 sale de `CsvSink::write_rows`
(`src-tauri/src/import_export/export.rs`), envuelto tras el trait `RowSink`.
La ruta *grid* (`run_export_grid`) lo llama **una vez** con las filas que envió
el webview; la ruta *tabla* (`run_export_table`) lo llama **una vez por página
de 1.000 filas** (`MAX_TABLE_PAGE_SIZE`) hasta que la tabla se acaba. La
cabecera se escribe en la primera llamada y solo ahí, así que la página 2 no
repite la de la página 1 (test: una sola línea `id,label,note` en un export de
2.505 filas = 3 páginas).

El mismo `RowSink` tiene un `JsonSink`, así que el framing de cada formato
vive en un sitio y las dos rutas no pueden divergir en escapado ni en
cabecera. Los tests unitarios de C5 (`csv_quotes_every_c5_character_…`,
`a_csv_read_back_holds_the_same_values_and_reexports_byte_identically`)
prueban ese único escritor.

### 2. El `csv` crate hace la lectura y la escritura

`csv = "1"` en `Cargo.toml`. Escritura: `csv::Writer` con
`Terminator::Any(b'\n')` fijado (no el `\r\n` por defecto del crate) aplica
RFC 4180 — comilla doble escapada por duplicado, campos con coma/comillas/saltos
envueltos. Lectura: `csv::Reader` con `has_headers(false)` para poder tratar la
cabecera como un registro más, validar columnas duplicadas y detectar BOM.

Por qué no a mano: el parsing de lectura (comillas duplicadas dentro de un
campo entrecomillado, saltos de línea embebidos, CRLF) es el semillero de bugs
sutil que el propio texto de C5 está diseñado para cazar; el crate ya lo hace
maduro y el coste (una dependencia pure-Rust ya presente en el árbol vía
`csv-core`/zlib) es despreciable.

### 3. Los ficheros van a `<config dir de kestrel>/exports/` y la ruta vuelve por IPC

Mismo precedente que `queries/` (KES-9): el backend decide la ruta
(`exports_dir() = kestrel_config_dir().join("exports")`), no hay plugin de
diálogo, y el comando devuelve la **ruta absoluta** ya canónica. El nombre es
`<slug del contexto>-<timestamp local YYYYMMDD-HHMMSS>.<ext>`; `slugify` deja
solo ASCII minúsculas/alnum, colapsa el resto en `-`, trunca a 40 caracteres y
cae a `export` si no queda nada. La creación usa `create_new` (jamás sobrescribe)
y ante una colisión en el mismo segundo reintenta con cola numérica
(`…-143042-1.csv`). El timestamp usa `chrono` (`chrono = "0.4"`): ya estaba en
el árbol vía tauri/serde_with, así que no añade dependencias transitivas
(mismo argumento que `uuid`/`getrandom` en KES-3).

Si un export falla a mitad, el fichero incompleto **se borra** y la ruta aparece
dentro del mensaje de error: un CSV truncado que parece completo es peor que
no tener fichero, y el error igual dice dónde se estaba escribiendo (C4).

### 4. JSON = array de objetos con nombre de columna, `null` para NULL

`[` + un objeto compacto por línea + `]` — una fila por línea hace el fichero
diffable. El orden de columnas del resultado se conserva dentro de cada objeto;
se serializa a mano (`json_row`) porque `serde_json::Map` es un `BTreeMap` y
alfabétizaría las columnas. NULL es `null`; los reales no finitos conservan los
tokens explícitos que la rejilla muestra (`NaN`, `Infinity`, `-Infinity`),
porque `serde_json` rechaza serializar un `f64` no finito como número.

### 5. El import recibe el **texto** del fichero y un mapeo explícito

El webview lee el fichero (`<input type="file">`) y manda su contenido como
string; el parseo vive en Rust, para que el producto tenga **un** parser
CSV/JSON. El mapeo llega como `[{source, target|null}]`: qué columna del
fichero alimenta a qué columna de la tabla es una decisión que el backend
**nunca adivina**. `target: null` descarta la columna del fichero por completo
— ni siquiera necesita existir en la tabla (test: `origen` ignorada).

El plan de mapeo se resuelve *antes* de escribir nada
(`mapping_plan`): una `source` que el fichero no tiene produce un `Err` legible
que lista las columnas reales del fichero, y las duplicadas (una fuente
mapeada dos veces, dos fuentes a un mismo destino) también. El parseo ocurre
dos veces (preview y exec) a cambio de no tener estado entre comandos.

`preview_import` parsea sin escribir para que la UI construya sus dropdowns
desde las columnas reales del fichero — el frontend no debe parsear CSV.

### 6. El import reutiliza el camino de escritura de la rejilla, fila a fila

Cada fila pasa por `db::write::run_insert_row` (INSERT anclado en el esquema:
`writable_target` → `plan_insert` → `bind_column_value`), el mismo camino que
la rejilla: quoting de identificadores, negación de vistas y parseo de tipos
por columna de destino intactos (`42` cae a INTEGER como entero y a TEXT como
`'42'`). Los valores del fichero viajan como `EditValue::Text` o `EditValue::Null`
y el motor decide. Un fallo de la primera fila que el motor rechaza **detiene
el import** y devuelve `Ok(ImportSummary)` con `imported_rows`, `failed_row`
(1-based entre las filas de datos) y `error`: las filas anteriores ya están en
la tabla y el recuento es con lo que un reintento tiene que contar (C4).
Un parseo o un mapeo que no resuelve es `Err`: no se intentó nada.

### 7. Fuera del hilo de UI

Los cuatro comandos (`export_grid`, `export_table`, `preview_import`,
`import_rows`) son `async` y ejecutan el trabajo bloqueante en
`tauri::async_runtime::spawn_blocking`, como todo el resto de comandos lentos
(ADR-006 §2): los drivers siguen siendo síncronos y la UI no se congela.

## Consecuencias

### Positivas

- El escapado de C5 está escrito y probado **una sola vez** y no puede divergir
  entre "exportar la rejilla" y "exportar la tabla".
- Exportar una tabla de 2.505 filas pasa por 3 páginas de 1.000 y produce un
  fichero con una única cabecera y 2.505 filas leíbles de vuelta.
- La ruta del fichero (C4) es una ruta absoluta real que la UI puede mostrar
  sin diálogo nativo.
- Importar reutiliza todo el contrato de escritura ya probado de la rejilla.
- Una mapeo inválido falla *antes* de la primera fila, no a media importación.

### Costes y límites conocidos

- **Una conexión y un round-trip por fila** en el import (sin transacción
  agrupada): es el coste de reutilizar `run_insert_row` tal cual en v1. Un
  import de N filas abre N conexiones; una transacción por lote sería una
  optimización futura que debe preservar el contrato de `failed_row`.
- **CSV y NULL son ambiguos por diseño**: un campo vacío es NULL en ambos
  sentidos; un `''` explícito no se puede distinguir de un NULL en CSV (JSON
  sí los distingue: `null` vs `""`).
- **BLOBs**: cruzan IPC como longitud de bytes (ADR-006 §3), así que ambos
  formatos escriben el mismo placeholder `<blob: N bytes>` que muestra la
  rejilla; un export byte-a-byte necesitaría un camino de lectura que el
  modelo IPC no tiene.
- **El fichero completo cabe en memoria** (el import recibe el texto entero y
  el parseo JSON materializa todos los elementos): suficiente para el uso v1;
  archivos de cientos de MB serían un límite a revisar.
- El import de JSON rechaza arrays/objetos anidados como valor de columna
  (un campo escalar no los puede guardar) con el lugar exacto del error.

## Verificación

- **Unitarias** (`cargo test --lib import_export`, 14): escapado C5 byte a
  byte (NULL vacío, coma, comilla doble duplicada, comilla simple sin comillas,
  LF y CRLF envueltos) + ida y vuelta (exportar → leer con nuestro parser →
  re-exportar a los mismos bytes), JSON con `null` y no finitos, cabecera única
  de columnas repetidas con sufijo `_2`, nunca sobrescribir, slug vacío,
  fila de anchura distinta deja el fichero sin crear (y borra el incompleto),
  resultado vacío con archivo válido, BOM, mapeo inválido legible, columna
  ignorada que no llega a insert, NULL/`null`/ausencia de clave.
- **Integración** (`tests/import_export_sqlite.rs`, 7): export de tabla de
  2.505 filas (>1 página) a CSV y JSON con recuento y cabecera únicos; grid
  export = filas exactas enviadas; import con columna ignorada (default de la
  tabla intacto); `source` inexistente → `Err` que lista las columnas del
  fichero y no escribe nada; `target` inexistente → `failed_row: 1` con
  `imported_rows: 0`; fallo UNIQUE a mitad → `imported_rows: 2`,
  `failed_row: 3` con las filas que sí llegaron verificadas en la tabla; export JSON → import a
  tabla copia idéntica (2.505 filas, 357 NULLs ida y vuelta); tabla
  inexistente y vista → resumen con el motivo y cero filas.
- **Baseline** en cierre: `cargo fmt --check`, `cargo clippy --all-targets
  --all-features -- -D warnings`, `cargo build`, `cargo test` (155 tests
  pasando, 0 fallos, 0 ignorados).
