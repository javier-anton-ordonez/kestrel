# ADR-003 — Runner Python "serverless" (subproceso `python3`) (KES-12)

- **Fecha:** 2026-09-23
- **Estado:** Propuesto (pendiente de revisión en KES-12)
- **Decisor:** desarrollador (validado por reviewer/tester en KES-12)
- **Relacionado:** [ADR-001](./adr-001-stack.md) §5 (Python "serverless" por subproceso externo), [ADR-002](./adr-002-connectors.md) (conectores v1), KES-3 (contrato `connections.json`), KES-13 (cifrado pendiente), KES-18 (workspace Python: editor, autocompletado y contexto por conexión)

## Contexto

Kestrel debe permitir ejecutar scripts Python desde la UI sin levantar ningún
servicio: el script corre como subproceso `python3` del proceso Tauri, con
acceso a las conexiones configuradas en la app (DSN/credenciales vía env) y su
salida/errores visibles en una consola en tiempo real. El contrato de config
está fijado por el pm en KES-3: `~/.config/kestrel/connections.json` con forma
`{"version":1,"connections":[{"id","name","engine":"sqlite|mysql|mariadb|redis","host","port","username","password","database","path"}]}` (consumidores leen este fichero o reciben el DSN por env — este runner hace ambas cosas: fija `KESTREL_CONFIG` al fichero y el helper Python lo lee).

Requisitos del ticket: la UI **nunca** se bloquea durante la ejecución, la
salida se transmite en tiempo real, hay stop/kill del proceso, guardia contra
salida desbocada, y una API Python mínima (`kestrel.connections()`,
`kestrel.sqlite()`, `kestrel.mysql()`, `kestrel.redis()`). Sin IA.

## Decisiones

### 1. Subproceso `python3` externo, stdlib en Python donde sea posible

- El runner lanza `python3 -u <script>` (flag `-u` → stdout sin buffering, la
  consola recibe las líneas al instante).
- `python3` se localiza en el `PATH` del proceso Tauri (`find_python3`). Si no
  existe, el comando falla con un error claro en la UI: *"no se encontró
  'python3' en el PATH…"*.
- El script y el helper `kestrel.py` se escriben en un directorio temporal
  (`kestrel-py-<pid>-<nanos>-<n>`) y se borran (best-effort) al terminar.
- `kestrel.py` se **embebe en el binario** (`include_str!`) y se escribe en el
  directorio temporal: el `PYTHONPATH` apunta ahí, así el helper viaja con la
  app (vale en dev y empaquetado) y el usuario solo hace `import kestrel`.

### 2. Contrato de entorno del subproceso (DSN/credenciales vía env)

| Variable | Contenido |
|---|---|
| `KESTREL_CONFIG` | Ruta al config de conexiones que el runner **inyecta en el hijo** (salida hacia el subproceso): la resuelve SIEMPRE vía `config::kestrel_config_dir()` — fuente única (KES-3/KES-17) — y NO es override de entrada: el runner ya no lee esta variable al arrancar (pre-KES-17 sí lo hacía). Precedencia de override *de entrada*: `KESTREL_CONFIG_DIR` → `XDG_CONFIG_HOME` → `HOME` |
| `PYTHONPATH` | Directorio temporal con el helper `kestrel.py` |

El subproceso la recibe ya resuelta; el helper Python usa `KESTREL_CONFIG`
como override de su fallback standalone (ver §7).

El helper no recibe credenciales por argumento: las lee del config (env →
fichero). Las credenciales viajan en claro en el config en v1 (decisión del
usuario, KES-13 pendiente) — anotado en la docstring del helper.

### 3. Modelo de hilos: la UI nunca se bloquea

- `run_python_script` (comando Tauri) hace solo el trabajo mínimo (reservar
  slot, escribir archivos, `spawn`) y devuelve **inmediatamente**.
- Toda la espera/lectura corre en `tauri::async_runtime::spawn_blocking`
  (tokio): stdout y stderr se leen en **dos hilos propios** (`BufReader` +
  `read_line`) y cada línea se emite por evento Tauri. Cuando ambas lectoras
  terminan, `child.wait()` obtiene el exit code y se emite el evento final.
- `stop_python` (comando Tauri) mata el proceso **inmediatamente** desde el
  hilo de la UI.

### 4. Contrato de eventos Tauri (tiempo real)

| Evento | Payload | Cuándo |
|---|---|---|
| `python://start` | `{pid}` | justo tras lanzar el subproceso |
| `python://output` | `{stream: "stdout"\|"stderr", line}` | por cada línea leída |
| `python://exit` | `{code}` | al terminar (code `-1` si murió por señal) |

El frontend se suscribe con `@tauri-apps/api/event.listen` (capability
`core:default` ya incluye listen/emit; sin cambios de capabilities).

### 5. Stop/kill del árbol de procesos completo (Unix)

- El subproceso se lanza en un **nuevo grupo de procesos**
  (`CommandExt::process_group(0)`, std de Rust): `pgid == pid` del hijo.
- `stop_python` hace `kill(-pid, SIGKILL)` vía crate `libc` (minimal, ya
  transitivo de tauri): mata el script **y sus hijos** (p.ej. un script que
  lanzó otro proceso), sin matar nada del padre.
- El slot de ejecución (estado `PythonState`, un script a la vez) lo libera el
  hilo de espera al terminar; `stop` no toca el slot (el hilo de espera hace
  `wait()` y emite `python://exit`).
- Límite de un script simultáneo: `run_python_script` sobre un slot ocupado
  devuelve error claro ("ya hay un script en ejecución…").

### 6. Guardia contra salida desbocada (runaway output)

- Tope de **20 000 líneas emitidas por stream y ejecución**. Al superarlo se
  emite **una sola vez** el aviso *"salida truncada…"* y el resto se sigue
  drenando (para no bloquear al hijo) pero sin emitir.
- El frontend además limita la consola visible a 5 000 líneas (FIFO).

### 7. API Python mínima (`kestrel.py`) y alcance v1

Superficie (docstring completa en el propio módulo):

- `kestrel.connections()` → lista de dicts del config (`KESTREL_CONFIG` o,
  en uso standalone, `_default_config_path()`: `KESTREL_CONFIG_DIR` →
  `XDG_CONFIG_HOME` → `HOME/.config/kestrel` → temp del SO, espejo de la
  resolución del runner); error claro si falta.
- `kestrel.find_connection(name_or_id)` → un dict por id o name.
- `kestrel.connect(dict)` → despacha por `engine` a sqlite/mysql/redis.
- `kestrel.sqlite(path)` → helper SQLite con `query(sql, params)` y
  `execute(sql, params)`; driver `sqlite3` **stdlib → funcional siempre**.
- `kestrel.mysql(host, port, user, password, database)` → requiere driver
  opcional `mysql-connector-python` (NO stdlib); error claro si falta.
- `kestrel.redis(host, port, password, db)` → requiere driver opcional
  `redis-py`; error claro si falta. `query("SET k 1")` ejecuta comandos
  arbitrarios (argumentos separados con `shlex`).

Forma de resultados (consistente con `QueryResult` de Kestrel, ADR-002):
`{"columns": [...], "rows": [[...]], "affected_rows": n}`.

**Alcance v1:** SQLite completo; MySQL/MariaDB y Redis "listos para usar en
cuanto se instale el driver" con error elegante. No se añaden dependencias
Python al proyecto ni se empaquetan drivers (decisión de alcance, no técnica;
puede revisarse si el usuario quiere drivers incluidos).

### 8. Dependencia nueva: `libc` (solo Unix, kill de grupo)

- Única dependencia añadida en KES-12 (`libc = "0.2"`, ya presente en el lock
  de forma transitiva). Justificación: `kill(-pgid, SIGKILL)` no existe en std.
- En plataformas no-Unix `stop` queda sin efecto (documentado); v1 es Linux
  (ADR-001 §6).

### 9. UI: workspace con explorador, editor resaltado y consola (KES-18)

- La superficie vive en el **workspace Python** del shell (KES-22), no en un
  overlay: a la izquierda el explorador de scripts `.py` guardados (KES-9,
  `QueryExplorer` con filtro de extensión) y a la derecha editor + consola.
- El editor es `CodeEditor.svelte`, el mismo componente con el que corre el
  SQL (KES-7): una capa de resaltado sobre un `<textarea>` (v1, explícitamente
  **sin** editor pesado tipo CodeMirror/Monaco). El conocimiento de lenguaje
  está detrás del contrato `editorLanguage.ts`; `sqlLanguage.ts` y
  `pythonLanguage.ts` lo implementan, de modo que lo que el popup ofrece y lo
  que el resaltado pinta salen de la misma función y no pueden divergir.
- El autocompletado de Python ofrece keywords y builtins, `kestrel.` (la API
  del helper), `db.` (los métodos del handle) y las tablas del esquema activo
  dentro de la cadena de un `db.query("…")` que se está escribiendo.
- La consola es `PythonConsole.svelte`: se suscribe a los eventos de §4, mantiene
  las últimas 5 000 líneas (FIFO, §6) y una línea de estado (listo / en
  ejecución con PID / código de salida). El workspace vacía la consola en cada
  Run, que es quien sabe cuándo empieza uno.
- Run, Stop y el guardia de conexión viven en el workspace: ver §10.

> Nota histórica: en KES-12 esta superficie era `PythonPanel.svelte`, un panel
> con `<textarea>` propio abierto desde un botón de la topbar. KES-18 la
> reemplaza por el workspace y borra el panel.

### 10. Contexto Python por conexión (KES-18)

- **El script del usuario no lleva setup**: ni imports de drivers, ni venv, ni
  requirements, ni credenciales — solo lógica sobre el helper. Es la promesa
  del ticket ("mini entorno embebido") y la razón de que el launcher exista.
- **El contexto se re-monta por ejecución.** El frontend llama a
  `run_python_script` con `{ script, connection }` en cada Run, donde
  `connection` es la `ConnectionEntry` completa de la UI (o `null`): lo que
  cambia al cambiar de conexión es esta llamada, nunca el fichero en disco.
- De esa entrada el runner se queda solo con el `id` y lo exporta como
  `KESTREL_CONNECTION_ID`; el launcher monta
  `db = kestrel.connect(kestrel.find_connection(id))`, que **relee el config**.
  Por eso las credenciales nunca viajan por el IPC: sale del `connections.json`
  que KES-13 cifrará, y el mismo script corre contra otra BD sin reescribirse.
- **Sin conexión no hay `db`.** Con `connection: null` (o id vacía) el launcher
  no inyecta nada y el primer uso de `db` falla con
  `NameError: name 'db' is not defined`, que dice lo que falta mejor que un
  `AttributeError` sobre `None`. La UI prefiere **bloquear** el Run en ese caso
  y avisar, en vez de lanzar un script que fallará a ciegas.
- Los scripts `.py` viven en la carpeta de la conexión (store de KES-9), así
  que explorador, aperturas y guardados son por conexión también.

## Pruebas

- Unit (src-tauri/src/python.rs): resolución de `python3` (PATH inyectable),
  fallback de `config_path()`, script trivial → stdout, raise → stderr +
  exit != 0, `KESTREL_CONFIG` visible en el hijo, tope de líneas con aviso
  único, fallo de spawn con error claro.
- Integración (src-tauri/tests/python_runner.rs, subproceso real):
  `print("hola")`, raise con traceback, env del hijo, **SQLite real vía API**
  (crea BD temporal, DML + SELECT), despacho `connect()` por engine con config
  JSON, errores elegantes de MySQL/Redis sin driver, config ausente, y
  "python3 ausente" (PATH vacío, con candado para no pisar otros tests).
- Frontend (KES-18, `node --test`): `pythonLanguage.test.ts` — tokenizado
  (comentarios, literales, números) y los tres contextos de autocompletado,
  más los **test anti-deriva** que leen `kestrel.py` y `python.rs` y comparan
  `__all__` ↔ `KEYSTREL_MEMBERS` en ambas direcciones, los métodos públicos del
  handle SQLite ↔ `DB_MEMBERS`, y `_globals` del launcher ↔ `CONTEXT_GLOBALS`:
  añadir una función al helper sin ofrecerla (o al revés) rompe la suite.
  `api.test.ts` — el payload de `run_python_script` lleva
  `{ script, connection }`; `pythonConsole.test.ts` — tope FIFO y línea de
  estado; `queryTree.test.ts` — el filtro de extensión del explorador.
- E2E manual: ver sección de resultados del ticket.

## Consecuencias

- El editor de scripts queda funcional sin depender de KES-3 (el helper lee el
  config aunque aún no exista → error claro). Cuando KES-3 escriba
  `connections.json`, los scripts leerán las conexiones reales sin cambios.
- `stop` mata el grupo completo: scripts que lancen subprocesos propios no
  quedan huérfanos.
- Una ejecución a la vez es intencional en v1 (sencillez y predictibilidad);
  colas/múltiples runners pueden reevaluarse si el usuario lo pide.
- Pendiente (fuera de alcance): cifrado de credenciales (KES-13). Cubierto ya:
  resaltado de sintaxis y autocompletado (KES-18) y persistencia de scripts
  entre sesiones (store de KES-9, con `.py` en la carpeta de la conexión).