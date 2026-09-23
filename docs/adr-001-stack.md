# ADR-001 — Stack y decisiones de producto (kickoff)

- **Fecha:** 2026-09-23
- **Estado:** Aceptado (decisiones con el usuario en la sesion de kickoff)
- **Decisor:** usuario + pm

## Contexto

Se quiere una aplicacion de escritorio para visualizar y gestionar multiples bases de datos, inspirada en la estetica de https://www.dbpro.app/ (cliente de pago con limite de tabs en el plan gratis). Debe ser rapida y fluida, todo el backend en Rust, y permitir ademas ejecutar funciones SQL y scripts Python "serverless" sin levantar un servicio. El nombre elegido es **Kestrel** (sustituye a `dbvisualizer`, que colisiona con el producto comercial DbVisualizer).

## Decisiones

### 1. Nombre: Kestrel
El paquete Rust se renombra de `dbvisualizer` a `kestrel`. La carpeta del repo se puede mantener como este (decision opcional del usuario).

### 2. UI: Tauri 2 + Svelte (TypeScript)
- Tauri 2 (webview multiplataforma) por la estetica moderna tipo DBPro.
- Svelte como frontend: reactividad simple y bundle pequeno para una app muy fluida.
- El core (conexiones, SQL, rendimiento) es 100% Rust.

### 3. Bases de datos en v1: SQLite, MySQL, MariaDB, Redis
- Motores v1: SQLite, MySQL, MariaDB, Redis.
- Fuera de v1: PostgreSQL, SQL Server (MSSQL), MongoDB, ClickHouse (se anaden luego con la misma arquitectura de conectores).
- Redis requiere vista especial (keys browser + CLI), no es SQL.

### 4. Seguridad de credenciales: POSPUESTA
- El usuario decidio no implementar cifrado de credenciales por ahora.
- En v1 las conexiones se guardan en claro en un config local (tarea KES-3).
- Obligatorio antes de distribuir: keychain del SO o archivo cifrado con contrasena maestra (tarea KES-13).
- Candidatos futuros: crate `keyring` (keychain del SO) / almacen local cifrado tipo KeePass.

### 5. Python "serverless": subproceso `python3` externo
- Los scripts Python se ejecutan como proceso externo `python3`, con DSN/credenciales via env.
- Alternativa descartada por ahora: Python embebido con `pyo3` (binario mas pesado, compilacion mas compleja). Se puede reevaluar si el externo queda corto.

### 6. SO objetivo: Linux (v1)
- Windows y macOS quedan como objetivo posterior. El stack (Tauri) permite portar.

### 7. Crates de acceso a BD: POR DECIDIR en KES-2
- SQLite: candidatos `rusqlite` / `sqlx`.
- MySQL/MariaDB: candidatos `mysql_async` / `mysql` (o `sqlx`).
- Redis: candidato `redis-rs`.
- Se decidira en la tarea KES-2 con una prueba de concepto y se registrara aqui (ADR-002).

## Consecuencias

- El backlog del proyecto vive en `backlog.json` (tracker JSON unico; sustituye a `BACKLOG.md`).
- Las tareas usan el prefijo `KES-N`.
- La estetica objetivo: dark theme, layout estilo DBPro (sidebar de conexiones/esquema, area principal con tabs de queries/tablas, editor SQL).