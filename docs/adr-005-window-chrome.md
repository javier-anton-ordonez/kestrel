# ADR-005 — Custom window chrome (KEStrel KES-16)

- **Fecha:** 2026-09-24
- **Estado:** Aceptado (ticket KES-16, rama `feat/kes-16-window-chrome`)
- **Decisor:** desarrollador (validado por pm/reviewer en la rama)

## Contexto

Con `decorations: false` (sin chrome del SO), la ventana pierde la barra de
título nativa y con ella minimizar/maximizar/cerrar y el arrastre. Kestrel debe
dibujar su propio chrome estilo DBPro: topbar arrastrable, controles
min/max/close propios, y doble-click en la topbar para maximizar/restaurar.

## Decisiones

### 1. `decorations: false` en `tauri.conf.json` (app.windows[0])
Ventana sin barra nativa; el drag region y los controles los pinta la app.
Solo Linux en v1 (ADR-001 §6).

### 2. Drag + doble-click NATIVOS de Tauri (sin handler JS propio)
- El drag region se declara en el `<header>` de cada vista con
  `data-tauri-drag-region="deep"` (App.svelte en la home y
  WorkspaceShell.svelte en el workspace; antes App.svelte y SchemaViewer.svelte,
  que KES-22 sustituyó por el shell de workspaces).
  `deep` propaga el arrastre a todo el subárbol (marca + área vacía) y Tauri
  excluye automáticamente los elementos clicables (botones Python/gear/refresh/
  window-controls) vía `isClickableElement` en su `drag.js` inyectado.
- En Linux, `drag.js` de Tauri 2.11 maneja el doble-click nativamente
  (`e.detail === 2 → internal_toggle_maximize`), que ya viene permitido por
  `core:window:default` — **no** hace falta un `ondblclick` propio.
- Permisos extra necesarios (no están en `core:window:default`):
  `core:window:allow-start-dragging` (drag), `allow-minimize`,
  `allow-toggle-maximize`, `allow-close` (botones). Todos añadidos en
  `src-tauri/capabilities/default.json`.

### 3. Controles propios vía API JS de Tauri (`@tauri-apps/api/window`)
Componente compartido `src/lib/components/WindowControls.svelte` (min /
max-restore / close) renderizado al final de la topbar en AMBAS vistas. Usa
`getCurrentWindow()` (minimize / toggleMaximize / close) en lugar de comandos
Rust: menos superficie de código, mismas capabilities.
- El icono max↔restore se sincroniza con `isMaximized()` + `onResized`
  (`core:event:allow-listen` ya está en `core:default`).
- Estética DBPro: iconos línea 14px stroke 1.5, hover `--surface-hover`,
  close con hover rojo `--error`.

### 4. Capabilities JSON: SIN comentarios
El parser de capabilities de Tauri (build script) rechaza comentarios `//`
(`failed to parse JSON`). Se eliminaron del fichero; el rationale vive en este
ADR y en el mensaje de commit.

## Alternativas descartadas

- **Handler JS propio de doble-click** (ondblclick → toggleMaximize): redundante
  en Linux, Tauri lo hace nativo; además duplicaría el toggle en plataformas
  donde el nativo ya exista.
- **Comandos Rust para min/max/close**: innecesario; la API JS del frontend
  cubre lo mismo con las mismas permissions.

## Estado

Pendiente de verificación visual por tester (WM del usuario: X11/Wayland).