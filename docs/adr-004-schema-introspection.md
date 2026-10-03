# ADR-004 — Explorador de esquema (KES-4): modelo, PRAGMA vs information_schema, trait

- **Fecha:** 2026-09-24
- **Estado:** Aceptado (revisado en KES-4; SQLite verificado por tests unit/integración; MySQL/MariaDB verificado en vivo contra contenedor `mysql:8` el 2026-09-24)
- **Decisor:** desarrollador
- **Relacionado:** [ADR-002](./adr-002-connectors.md) §3 (trait `Connector`, sync v1) y [ADR-001](./adr-001-stack.md)

## Contexto

KES-4 pide un árbol de esquema para motores SQL: tablas/vistas → columnas
(nombre, tipo, nullable), claves primarias/foráneas e índices, con refresh
manual. La vista especial de Redis es KES-11 (fuera de alcance). Hay que
decidir:

1. **Dónde vive la introspección** (trait `Connector` vs módulo separado).
2. **El modelo de datos** que la UI consume (una sola forma para SQLite y MySQL).
3. **El mecanismo por motor** (PRAGMA para SQLite, `information_schema` para MySQL).
4. **Cómo se expone como comando Tauri** sin bloquear la UI.

## Decisiones

### 1. El trait `Connector` gana un método `schema()` con default "no soportado"

- `Connector::schema(&mut self) -> Result<SchemaTree, ConnectorError>` se añade al
  trait con una implementación por defecto que devuelve
  `ConnectorError::Other("schema introspection is not supported for the <engine> engine")`.
- SQLite y MySQL/MariaDB lo sobreescriben; Redis conserva el default (la vista
  Redis es KES-11 y la UI ni siquiera invoca `get_schema` para `engine == redis`).
- Rationale: el trait ya es *per-engine semantics* (ADR-002: `list_objects` es
  "tablas" en SQL y "keys" en Redis). Añadir el método con default evita
  downcasting de `Box<dyn Connector>` (requeriría `Any`) y evita dobles conexiones
  (re-abrir un connector tipado desde el config). El coste — un default en el
  trait — es mínimo y la UI recibe un error *marcado* (`UNSUPPORTED_MSG_PREFIX`)
  que puede distinguir de un fallo real de motor.

### 2. Modelo de datos compartido (serde camelCase, una forma para ambos motores)

```rust
SchemaTree { database: String, objects: Vec<SchemaObject> }
SchemaObject { name, kind: Table | View, columns, primary_key, foreign_keys, indexes }
SchemaColumn  { name, data_type, nullable }
SchemaForeignKey { name: Option<String>, column, referenced_table, referenced_column }
SchemaIndex   { name, columns: Vec<String>, unique }
```

- `primary_key` es una lista ordenada (PK compuestas soportadas).
- `foreign_keys` expone un par por columna; una FK compuesta aparece como varios
  pares que comparten `name` en MySQL (`CONSTRAINT_NAME`) y `None` en SQLite
  (PRAGMA `foreign_key_list` no expone nombres de constraint). Agrupar
  constraints compuestos en una sola entrada es una mejora v2 si la UI lo pide.
- `data_type` es el tipo tal cual lo reporta el motor: "INTEGER"/"TEXT" en
  SQLite, `COLUMN_TYPE` en MySQL (p. ej. `varchar(255)`).
- **Nullabilidad de columnas PK**: PRAGMA `table_info` reporta `notnull=0` para
  `INTEGER PRIMARY KEY` (SQLite no deriva NOT NULL de la PK), pero un miembro de
  PK nunca puede ser NULL. SQLite marca los miembros de PK como `nullable=false`
  para que el árbol coincida con lo que MySQL reporta (`IS_NULLABLE='NO'`).

### 3. SQLite → PRAGMA (introspección canónica y estable entre versiones)

- Objetos: `sqlite_master` con `type IN ('table','view')`, excluyendo `sqlite_%`.
- Columnas + PK: `PRAGMA table_info(name)` (notnull → nullable; columna `pk` con
  ordinal > 0 → miembros de PK ordenados).
- FKs: `PRAGMA foreign_key_list(name)`; columnas `table`/`from`/`to`. Un `to`
  ausente (referencia implícita `REFERENCES t`) se resuelve a la PK de la tabla
  referenciada. Sin nombre de constraint (None).
- Índices: `PRAGMA index_list(name)` filtrando `origin='pk'` (el auto-index de la
  PK ya se expone como PK) + `PRAGMA index_info(name)` para las columnas;
  índices de expresión se muestran como `(expression)`.
- Los nombres van entrecomillados (`"name"`) porque PRAGMA no acepta bind params;
  los nombres provienen de `sqlite_master` (ya son identificadores válidos).

### 4. MySQL/MariaDB → `information_schema` con parámetros nombrados

- Objetos: `information_schema.TABLES` con `TABLE_TYPE` ('BASE TABLE' / 'VIEW').
- Columnas: `information_schema.COLUMNS` (`COLUMN_NAME`, `COLUMN_TYPE`,
  `IS_NULLABLE`), ordenadas por `ORDINAL_POSITION`.
- PK: `KEY_COLUMN_USAGE` con `CONSTRAINT_NAME = 'PRIMARY'`.
- FKs: `KEY_COLUMN_USAGE` con `REFERENCED_TABLE_NAME IS NOT NULL`, agrupadas por
  `CONSTRAINT_NAME` (el nombre real del constraint, a diferencia de SQLite).
- Índices: `information_schema.STATISTICS` excluyendo `INDEX_NAME = 'PRIMARY'`
  (la PK se expone aparte); agrupados por índice en Rust (el crate `mysql` 28 no
  viene con `derive`/`FromRow`, así que se decodifica con tuplas `FromRow` — las
  tuplas de hasta 12 elementos implementan `FromRow` de `mysql_common`).
- El nombre de esquema se pasa como parámetro nombrado (`:schema`/`:table`) — el
  crate `mysql` 28 solo tiene macro de params **nombrados** (`params! { "k" => v }`
  → `Params::Named`), nunca se interpola el valor en el SQL.

### 5. Comando Tauri `get_schema` con `spawn_blocking`

- `db::schema::load_schema(entry)` es lógica pura (config → `db::connect` →
  `Connector::schema`), igual que `config::run_connection_test`; el comando la
  envuelve en `spawn_blocking` (la introspección hace varios round-trips por
  objeto y no debe congelar la UI).
- Errores: reutiliza `config::friendly_error` (hecho `pub(crate)`) para el mismo
  estilo de mensaje que `test_connection` (prefijo con el motor).
- Entrada: el `ConnectionEntry` guardado (misma forma que `test_connection`); la
  UI no necesita gestionar conexiones abiertas en v1 (cada llamada conecta).

### 6. UI (vista workspace, spec §"Vista de base de datos")

- Abrir una conexión desde `ConnectionCard` (acción "Open" nueva en el card —
  el clic principal sigue siendo editar, que es el contrato de KES-3) monta
  `SchemaViewer`, que reemplaza la home y sigue la estética del spec: sidebar
  `#151619` de ~280-330px, nombre de conexión arriba, sección "Tables" con
  iconos de refresh/buscar, árbol expandible tabla/vista → columnas, y panel de
  detalle con columnas/PK/FK/índices. Refresh manual = re-invocar `get_schema`.
- Redis: `SchemaViewer` no invoca el backend y muestra un placeholder amigable
  ("vista Redis en KES-11").
- Manejo de estado mínimo en App.svelte (`opened: ConnectionEntry | null`); el
  resto del estado vive dentro de `SchemaViewer` siguiendo el patrón de
  `ConnectionForm`/`Modal`.

## Verificacion en esta maquina (2026-09-24)

| Motor | Entorno | Resultado |
|---|---|---|
| SQLite | local (`rusqlite` bundled) | **VERIFICADO** — 2 tests unit (`schema_introspection_lists_...`, `..._composite_pk_...`) + 2 tests de integración (`tests/schema_sqlite.rs`) |
| MySQL/MariaDB | contenedor docker `mysql:8` (ver [ADR-002](./adr-002-connectors.md) §4) | **VERIFICADO LIVE** — `tests/schema_mysql_live.rs`, que lleva `#[ignore]`: con `KESTREL_TEST_MYSQL_URL` apuntando al contenedor de §4 y `-- --ignored` |

```bash
# SQLite (siempre disponible): parte del baseline.
cargo test --test schema_sqlite

# MySQL/MariaDB en marcha (contenedor y DSN exactos en ADR-002 §4). Los tests
# live llevan #[ignore]: sin -- --ignored salen como "ignored" sin ejecutar nada.
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
  cargo test --test schema_mysql_live -- --ignored
```

Nota: en MySQL el nombre de una FK inline se escribe con `CONSTRAINT name FOREIGN
KEY (...)`; `FOREIGN KEY name (col)` sin `CONSTRAINT` es ignorado por el servidor
(autogenera `<table>_ibfk_N`). El test usa la sintaxis canónica.

## Consecuencias

- La introspección vive en `src-tauri/src/db/schema.rs` (tipos + comando) y en
  `sqlite.rs`/`mysql.rs` (métodos `schema`), documentada en los headers.
- El trait `Connector` crece solo con un método default → ninguna implementación
  existente se rompe (Redis, tests, example).
- `SchemaTree` es la forma estable que la UI consume; el data grid (KES-5) y el
  editor SQL (KES-6) reutilizarán el mismo tree para la sidebar del workspace.
- Pendiente para tickets futuros: agrupar FK compuestas por constraint (v2),
  ordenar/grupar tablas por esquema cuando MySQL tenga múltiples schemas
  (v1: un solo schema por conexión), y la vista diagrama (spec §Diagrama).