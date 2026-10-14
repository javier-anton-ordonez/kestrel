# ADR-012 — NULL explícito, columnas no escribibles y writes que no aterrizan (KES-28)

- **Fecha:** 2026-10-13
- **Estado:** Aceptado
- **Relacionado:** [ADR-002](./adr-002-connectors.md) (dialectos y bind posicional), [ADR-004](./adr-004-schema-introspection.md) (lectura del catálogo), [ADR-006](./adr-006-virtualized-data-grid.md) §4 (binarios en la grilla), [KES-28](../backlog.json)

## Contexto

Editar una celda en la grilla de datos tenía un hueco: no había forma de
escribir NULL. Borrar el texto dejaba la celda "vacía" y el write se suprimía
(texto vacío = sin cambio), de modo que una columna no podía ponerse a NULL ni
con un UPDATE ni con un INSERT — una columna ausente de un INSERT se resuelve
con el `DEFAULT` del motor, no con NULL. Además, las columnas binarias y
espaciales llegan a la grilla con solo su longitud (`TableCell::Binary {
byte_length }`, ADR-006 §4): no hay bytes que escribir, y un intento de write
debía fallar con mensaje legible y no con un error desconocido en la frontera
IPC (antes de este ticket `EditValue::Blob` solo existía para eso).

## Decisiones

### 1. NULL explícito como valor del editor

- Acción NULL dedicada en la celda abierta del editor (botón "NULL" cuando
  `column.nullable`): `withDraftNull` marca la columna actual con un NULL
  explícito.
- El NULL viaja con el mismo tag del wire (`{ type: "null" }` →
  `EditValue::Null`) y se bindea al `NULL` del motor en ambos conectores v1
  (`bound_values` de cada motor: `Value::Null` en SQLite, `Value::NULL` en
  MySQL/MariaDB).
- Semántica idempotente: un NULL sobre una columna que ya es NULL no es un
  cambio (el write se suprime como cualquier no-op); NULL después de texto
  gana, y texto después de NULL gana.
- La grilla no decide nulabilidad ni validez: una columna NOT NULL sigue
  enviando su NULL al motor, y el error del motor (p. ej. `NOT NULL
  constraint failed: people.name` en SQLite; `Column 'name' cannot be null`
  / 1048 en MySQL/MariaDB) es lo que ve el usuario en `writeFailed`.

### 2. Columnas no escribibles en v1 (binarias y espaciales)

- `is_opaque_type` (`type_family.rs`) decide qué tipo de columna no es
  escribible, a partir del nombre base del tipo (`base_type_name`), sin tocar
  `ColumnFamily`: el family sigue siendo útil para parsear y ordenar, la
  opacidad es otra dimensión — una columna espacial `POINT` es de familia
  `Text` pero opaca.
- La grilla lo proyecta como `SchemaColumn.binary` (camelCase en el wire)
  para ocultar la edición y mostrar la razón.
- Un write que llega igualmente se rechaza donde toque: en `bind_column_value`
  para el valor ("column 'x' is a binary/spatial column and cannot be
  written") y en `anchor_bindings` para el ancla ("a binary value of column
  'x' (…) cannot identify a row").

### 3. Compare-and-set en el WHERE (writes que no aterrizan)

- Un UPDATE lleva siempre en su `WHERE` la clave de la fila **más los valores
  previos de las columnas que escribe**: las entradas extra del ancla se
  vuelven predicados de igualdad, y un valor previo NULL se compara con
  `IS NULL` (la única comparación portable que casa NULL; `<=>` no es
  portable y `IS` no es igualdad en MySQL/MariaDB).
- Si otra sesión cambió o borró la fila entre la lectura y el write, el
  `WHERE` no casa nada y el write aterriza 0 filas en vez de sobrescribir en
  silencio: los valores previos son el token del optimistic check, sin locks
  ni números de versión.
- 0 filas afectadas no es un error: significa "la fila ya no es lo que viste".
  Los motores v1 reportan filas *casadas* (MySQL/MariaDB con
  `CLIENT_FOUND_ROWS`), de modo que 0 nunca significa "nada cambió"; un fallo
  del motor viaja aparte, nunca como un cero.

### 4. Filas sin clave

- Una tabla sin clave primaria se ancla por fila completa, con la unicidad
  probada antes del write, y un NULL en una celda del ancla se nombra con
  `IS NULL` (el `= ?` nunca casa NULL).

## Consecuencias

- La racionalidad del compare-and-set vive aquí, no en un comentario de
  cuerpo: se elimina el comentario que `anchor_bindings` llevaba en el WIP y
  el `//!` de `write.rs` enlaza este ADR.
- `writeSavedNothing` del frontend renderiza el caso de 0 filas como "Nothing
  was saved: no row matched that row anymore."; el mensaje del motor llega tal
  cual en `writeFailed` (errores strict visibles).
- Los opacos no se pueden escribir en v1; cuando exista un editor de bytes
  (ticket futuro) esta decisión se revisa.
- Los tipos textuales (ENUM/SET/JSON) siguen editables: el error estricto del
  motor es el contrato, no una validación tipada en la grilla.
