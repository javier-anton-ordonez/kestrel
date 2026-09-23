# IDEAS · Kestrel

Repositorio de ideas y dirección de producto. Las ideas pueden estar a medio cocinar; el `pm` se encarga de convertirlas en entradas accionables de `backlog.json`. Decisiones de stack confirmadas en [`docs/adr-001-stack.md`](docs/adr-001-stack.md).

## 🌟 Idea favorita del usuario: la web de DB Pro

El usuario quiere algo como la **web de [https://www.dbpro.app/](https://www.dbpro.app/)** para este proyecto. Apuntado como inspiración directa de producto/posicionamiento:

- Página de producto clara y moderna: *"Work With Your Databases Like A Pro"* — explores/query/manage de BD con app de escritorio bonita.
- **Pitch sencillo arriba + descargas** (macOS / Windows / Linux): landing que vende la app antes de pedir nada.
- **Conectores como sección clave**: logo-array de BDs soportadas (PostgreSQL, MySQL, SQLite, MongoDB, MariaDB, ClickHouse, Redis, MSSQL, + hosted: Supabase, Neon, Turso, PlanetScale…). Transmite "tráeme tus BDs" sin fricción.
- **Feature cards con imagen y descripción corta** (Data Browser, SQL Editor, Schema Explorer, Dashboards, Import/Export, Query History, Inspector, AI).
- **Roadmap público #BuildInPublic** (Completed / In Progress / Not Started → emoji de avance).
- **Self-hosted / web workspace** como segunda vía: correr en el navegador con Docker para equipos.
- Pricing freemium simple (Free / One-Time / Monthly).

Idea aterrizada para Kestrel (Rust): la **web** de dbpro.app es el *target de UX*, no necesariamente el modelo de negocio. Nuestro producto es una **app Rust de visualización de BDs** con esa estética.

## Dirección de producto tentativa

- **Norte (moonshot):** cliente de BD "pro" en Rust con el look-and-feel de la web de DB Pro.
- **Recordar en cada capa:** visualización > texto (esquemas, relaciones, ERD), velocidad (Rust), cero-config para datos locales, y opcionalmente AI en el futuro (los LLM van por fuera).

## Posibles features / MVP

1. Conectar y **listar BDs/tablas** (empezar fuerte por SQLite y PostgreSQL).
2. **Data browser**: grid de filas, ordenación, filtrado, paginación, edición inline.
3. **SQL editor**: ejecutar queries y ver resultados en tabla, historial.
4. **Schema explorer visual**: ver tablas, columnas, tipos y relaciones.
5. **Inspector de registro**: detalle de una fila con sus relaciones y metadatos.
6. Import/export CSV/JSON.
7. Feed de ideas → backlog.json.

## Stack Rust — notas

- **End-to-end lo más en Rust posible.** **Decidido (ADR-001):** **Tauri 2** (desktop, webview) + **Svelte** (TypeScript) para el frontend; el core es Rust. egui/web (Leptos) descartados por ahora.
- Acceso a BD **v1**: `rusqlite`/`sqlx` (SQLite), `mysql_async`/`mysql` (MySQL/MariaDB), `redis-rs` (Redis). PostgreSQL, MSSQL, MongoDB, ClickHouse: fuera de v1 (crates exactos a decidir en KES-2/ADR-002).
- Candidatos a no quedar hartos de reinventar: `datafusion` para análisis/consultas sobre tablas en memoria (muy prometedor para un data browser rápido).
- Probar/medir con MySQL/MariaDB y Redis locales (instalación local o `docker-compose`) durante el desarrollo.

## Fuera de alcance (por ahora)

- IA integrada (guardada como idea de fase 2).
- Modo "studio web self-hosted" (guardado como fase 2/3).