# ADR-011 — Redis workspace: key browser, inspector, editor and CLI (KES-11)

- **Fecha:** 2026-10-13
- **Estado:** Aceptado
- **Relacionado:** [ADR-002](./adr-002-connectors.md) §4 (receta del contenedor `kestrel-redis-test`), [ADR-006](./adr-006-virtualized-data-grid.md) §4 (binarios), [KES-11](../backlog.json)

## Contexto

El rail de workspaces (KES-22) reservaba el slot "redis" para este ticket. El
conector Redis ya existía (KES-2) y exponía `list_objects` y `execute`, con
`parse_command` inicial usando `split_whitespace` marcado como pendiente para
KES-11. Hay que cumplir la promesa del `//!` de `redis.rs`: paginacion real
con cursor, sin materializar el keyspace.

## Decisiones

### 1. Listado con SCAN, nunca KEYS

- Comando Tauri `scan_keys(config, request) -> RedisScanPage`.
- `RedisScanRequest`: `{ cursor?, limit?, match?, type? }` (serde camelCase).
- `RedisScanPage`: `{ keys: [{ key, type, ttl }], nextCursor, done }`.
- Pagina acotada en el backend: 100 por defecto, 500 maximo. El cursor es opaco
  para el frontend.
- `MAX_KEYS_LISTED` desaparece y no hay ninguna ruta que enumere el keyspace
  entero; `TYPE` y `TTL` se resuelven por key de la pagina (`scan_batch`).

### 2. Inspector por tipo, paginado

- `inspect_key(config, request) -> RedisInspectPage`, `request: { key, cursor?, limit? }`.
- Proyecciones: string -> `GET`; hash -> `HSCAN`; list -> `LRANGE`; set -> `SSCAN`;
  zset -> `ZRANGE WITHSCORES`; stream -> `XRANGE` acotado.
- `RedisValueView` tipado por `kind`: `missing`, `scalar`, `hash`, `list`, `set`,
  `zset`, `stream`. Cada coleccion lleva `total`, su pagina y `nextCursor`/`done`.
- Una key expirada/borrada entre el listado y el clic proyecta `missing`; un
  valor nil de una key existente es `scalar { kind: "nil" }`. Los dos se
  distinguen.

### 3. Binarios

- Un bulk string que no es UTF-8 valido es `RedisScalar::Binary { byteLength, hex, truncated }`
  con vista hexadecimal acotada a 256 bytes. Nunca se convierte con perdida
  (criterio KES-28). Lo mismo para miembros no textuales de colecciones.
- `RedisScalar::to_bytes` devuelve `None` para nil o binario truncado, de modo que
  esos valores no se usan como dirección de escritura.

### 4. Edición por tipo

- `edit_key(config, request) -> RedisEditResult { affected, page }`, releyendo la
  key tras escribir.
- Acciones: `setString`, `setField`, `deleteField`, `setListItem`, `appendItem`,
  `removeListItem`, `addMember`, `removeMember`, `expire`, `persist`, `delete`.
- Mapeo: string SET; hash HSET/HDEL; list LSET/RPUSH/LREM; set SADD/SREM;
  zset ZADD/ZREM; TTL EXPIRE/PERSIST; borrado completo DEL.
- El borrado de la key entera pide confirmacion en la UI nombrando la key.
- Escritura pesimista y anclada: editar el elemento N se hace contra el valor
  que el servidor devolvió para ese N (`anchor`); si cambió por debajo, la
  escritura no se aplica y se avisa.

### 5. Parser del CLI

- `parse_command(line) -> Result<Vec<String>, _>` en `redis.rs`: comillas simples
  y dobles agrupan tokens con espacios, la barra invertida escapa; sustituye el
  antiguo `split_whitespace`. Funcion pura con tests unitarios. Una linea vacia
  no se envia (error).
- Reutiliza `run_query` (elige `ScriptDialect::Redis`, un comando por linea).
- Salida a traves de `QueryResults`: escalar, nil (lista vacía), lista de n
  elementos; un error de servidor es error, no valor.
- FLUSHALL y FLUSHDB piden confirmacion antes de enviarse; el resto va directo.
- El historial es solo de sesion y no se persiste.

### 6. Layout

- Rail (KES-22) + columna de keys (260-300px) + panel de valor + consola del
  CLI debajo. Tokens de la spec DBPro, iconos del vocabulario `LineIcon`.
- Sin `<svg>` crudo nuevo.

### 7. Separacion modulo/componente

- Toda la logica de paginacion, filtro, seleccion, formateo y operaciones por
  tipo vive en `src/lib/redisBrowser.ts` + `.test.ts`; los `.svelte` no deciden
  el tipo de una key ni si expiro.
