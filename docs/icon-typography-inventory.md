# Inventario de iconos y tipografía (KES-61)

- **Fecha:** 2026-12-24
- **Ticket:** KES-61 (absorbe KES-25 «Un solo vocabulario de iconos»)
- **Rama:** `feat/kes-61-icon-typography-audit`
- **Estado:** normalización mecánica aplicada; decisiones subjetivas abajo, sin bloquear.

## 1. Iconos — inventario

Origen posible: **vocabulario** (`LineIcon` + `src/lib/icons.ts`), **SVG inline**
(dibujado a mano en el componente), **emoji/glifo** (carácter Unicode en el
marcado) u **otro** (CSS, texto).

### 1.1 Migrados a LineIcon en este ticket (los 20 SVG inline funcionales)

| Componente | Icono | Origen antes | Tamaño antes | Ahora (glifo) |
|---|---|---|---|---|
| ConnectionCard | baldosa de motor | SVG inline | 14 px | `drum` 14 |
| ConnectionCard | estado «ok» de test | SVG inline (stroke 2) | 11 px | `check` 14 |
| ConnectionCard | estado «error» de test | SVG inline (stroke 1.8) | 11 px | `alert` 14 |
| ConnectionCard | abrir explorador | SVG inline | 14 px | `openExternal` 14 |
| ConnectionCard | ejecutar test | SVG inline (rayo) | 14 px | `bolt` 14 |
| ConnectionCard | editar | SVG inline | 14 px | `pencil` 14 |
| ConnectionCard | borrar | SVG inline | 14 px | `trash` 14 |
| ConnectionForm | estado «ok» | SVG inline (stroke 1.8) | 13 px | `check` 14 |
| ConnectionForm | estado «error» | SVG inline (stroke 1.8) | 13 px | `alert` 14 |
| DataGrid | refrescar | SVG inline | 14 px | `refresh` 14 |
| DataGrid | filtro | SVG inline | 14 px | `filter` 14 |
| DataGrid | distintivo tabla/vista | SVG inline | 14 px | `table` 14 |
| DataGrid | quitar chip de filtro | glifo `×` | texto | `close` 14 |
| QueryWorkspace | «run again» | SVG inline (triángulo) | 14 px | `play` 14 |
| QueryWorkspace | «remove from history» | SVG inline | 14 px | `close` 14 |
| WindowControls | minimizar | SVG inline | 14 px | `minimize` 14 |
| WindowControls | restaurar | SVG inline | 14 px | `restore` 14 |
| WindowControls | maximizar | SVG inline | 14 px | `maximize` 14 |
| WindowControls | cerrar ventana | SVG inline | 14 px | `close` 14 |
| Modal | cerrar diálogo | SVG inline | 14 px | `close` 14 |
| App.svelte | limpiar búsqueda | SVG inline | 12 px | `close` 14 |
| PageArrows | paginación prev/next | LineIcon (ya) | 13 px | `chevronLeft`/`chevronRight` 14 |

Glifos nuevos añadidos al vocabulario: `check`, `alert`, `close`, `refresh`,
`pencil`, `bolt`, `openExternal`, `minimize`, `maximize`, `restore`. Las
rutas son las de los SVG previos, de modo que el aspecto no cambia más allá
de la escala y del trazo 1.5/`currentColor` unificados.

### 1.2 Excepción admitida

| Componente | Icono | Origen | Motivo |
|---|---|---|---|
| App.svelte | logo de marca (Kestrel K) | SVG inline | **No es icono funcional:** marca a 32 px, trazo fijo 2.6 y blanco, deliberadamente fuera de la escala de 14-16 px. Documentado con comentario en el propio marcado y exento en `icons.test.ts` por `class="logo-mark"`. |

### 1.3 Ya en el vocabulario antes de este ticket (sin cambios)

WorkspaceShell (`back`, `panel`, `gear`), WorkspaceRail (registro dinámico a
16 px), App.svelte (`gear`, `search`, `drum`, `plus`, `folder`), SchemaTree
(`drum`, `chevronDown`, `eye`/`table`, `key`, `link`, `filter`), SchemaDetail
(`key`, `link`), QueryExplorer (`chevronDown`, `folder`/`code`), DataGrid
(`plus`, `trash`), RedisWorkspace (`search`, `trash` ×4).

### 1.4 Emoji, glifos de texto y «otros» (inventariados, no migrados)

| Ubicación | Qué | Origen | Decisión |
|---|---|---|---|
| DataGrid `.new-row-mark` | `✦` marcador de fila nueva | emoji | Se mantiene — decisión S1 abajo |
| ImportDialog `.map-arrow` | `→` entre columna origen y destino | glifo de texto (aria-hidden) | Se mantiene — decisión S2 |
| SchemaDetail `.item-arrow` | `→` en cabecera de chip | glifo de texto (aria-hidden) | Se mantiene — decisión S2 |
| SchemaTree (title) | `Foreign key → tabla` | dato de cadena en `title=` | Se mantiene (texto, no marcado) |
| ConnectionCard/ConnectionForm | `.spinner` «Testing…» | animación CSS | Se mantiene (no es icono) |
| App.svelte `.kbd` | «Ctrl K» | texto | Se mantiene (atajo, no icono) |

### 1.5 Invariante y su prueba

`src/lib/icons.ts` documenta que **toda fuente de icono funcional pasa por el
vocabulario**; `src/lib/icons.test.ts` lo hace cierto:

- falla ante cualquier `<svg>` crudo fuera de `LineIcon.svelte` (el escaneo
  cubre también `App.svelte`; solo exenta el logo por `class="logo-mark"`,
  con prueba de que la exención no tapa otros `<svg>` en ese fichero);
- falla ante cualquier `size` de `LineIcon` fuera de 14/15/16 px;
- comprueba que el renderizador fija `stroke="currentColor"`,
  `stroke-width="1.5"` y `fill="none"`, de modo que un icono migrado no puede
  conservar color fijo ni relleno heredado.

## 2. Tipografía — inventario por superficie

Tokens (único bloque, `src/app.css`): `--font-size-body: 13px`,
`--font-size-small: 11px`, `--font-size-title: 16px`,
`--font-weight-regular: 500`, `--font-weight-strong: 600`,
`--font-ui` (Inter + system stack), `--font-code` (JetBrains Mono + stack).
No se ha añadido ningún token en este ticket.

| Superficie | Familia | Tamaño | Peso |
|---|---|---|---|
| Global (body, `app.css`) | `--font-ui` | `--font-size-body` | `--font-weight-regular` |
| Títulos (h1 de rejilla, cabeceras de diálogo) | hereda `--font-ui` | `--font-size-title` | `--font-weight-strong` |
| Metadata incidental (9 declaraciones en 6 ficheros: QueryWorkspace, QueryExplorer, DataGrid, VaultDialog, Python/Redis workspace) | hereda | `--font-size-small` | hereda |
| Código y datos monoespaciados (SQL, JSON, claves Redis, identificadores de esquema, consola Python, previsualización de importación; ≈40 declaraciones en 14 ficheros) | `--font-code` | `--font-size-body`/`small` | tokens |
| Etiquetas UI sobre superficies de código (CodeEditor, DataGrid, ImportDialog) | `--font-ui` | tokens | tokens |
| Controles de formulario (button/input/select) | `font: inherit` / `font-weight: inherit` (UA) | — | — |
| RedisWorkspace — claves, `stream-id`, CLI, valor | **antes `monospace` suelto (4 declaraciones) → ahora `--font-code`** | tokens | tokens |

Valores sueltos encontrados: solo esas 4 familias `monospace` (normalizadas).
No hay ningún `font-size` ni `font-weight` suelto fuera del bloque de tokens:
`src/lib/typography.test.ts` ya lo exige y sigue verde.

## 3. Decisiones subjetivas para el usuario

Ninguna bloquea el resto; todas son gusto, no inconsistencia mecánica.

- **S1 — `✦` en la fila nueva (DataGrid):** ¿se mantiene el glifo Unicode o
  se añade un icono al vocabulario (p. ej. `plus` o un `sparkle` nuevo)?
- **S2 — flechas `→` de ImportDialog y SchemaDetail:** ¿se quedan como
  tipografía del texto o pasan a icono del vocabulario?
- **S3 — revisión visual de los glifos nuevos** (`check`, `alert`, `bolt`,
  `pencil`, `openExternal`, `refresh`, `close`, `minimize`, `maximize`,
  `restore`): las rutas heredan el aspecto de los SVG previos; si el usuario
  quiere otra forma (p. ej. check dentro de círculo) es cambio de gusto.
- **S4 — tamaño de los iconos de estado** (`check`/`alert` pasaron de 11/13 a
  14 px por la escala): si resultan grandes junto al texto de 11 px, la única
  salida dentro de la escala es rediseñar el glifo, no bajar de 14.
- **S5 — «run» con doble glifo:** el test de conexión usa `bolt` y el run de
  QueryWorkspace usa `play`; ¿se unifican bajo un solo glifo?
- **S6 — logo de marca:** queda fuera del vocabulario (documentado); tocar su
  trazo 2.6 o su color es decisión de marca, no de la escala de iconos.
