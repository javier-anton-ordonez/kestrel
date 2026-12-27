# Kestrel

**Kestrel** es un cliente de escritorio en desarrollo para explorar, consultar y
gestionar bases de datos. El proyecto combina un núcleo en Rust con una interfaz
moderna y ligera, con especial atención a la claridad visual y a una experiencia
de trabajo fluida.

> **Estado:** proyecto en desarrollo activo. Esta documentación es provisional:
> todavía hay funcionalidades, decisiones de publicación y tareas de producto
> pendientes.

## Propósito

Kestrel tiene dos objetivos:

- Crear un visor de bases de datos de escritorio que reúna conexiones,
  exploración de esquemas, consulta y trabajo con datos.
- Aprender y experimentar con el desarrollo de software asistido por IA,
  trabajando con agentes especializados y un harness que estructura la
  planificación, la implementación, las pruebas y la revisión.

El proyecto toma **DB Pro** como inspiración de producto y de experiencia visual:
[dbpro.app](https://www.dbpro.app/). Kestrel es un proyecto independiente; la
referencia es inspiración, no una afiliación ni una reproducción del producto.

La IA se utiliza como parte del **proceso de desarrollo**. La aplicación no debe
entenderse como un producto con funciones de IA generativa ya integradas; esa
posibilidad queda fuera del alcance actual.

## Alcance actual

La primera versión está orientada a Linux y contempla estos motores:

- SQLite
- MySQL y MariaDB
- Redis

El objetivo es ofrecer una experiencia de escritorio para administrar
conexiones, explorar estructuras y datos, trabajar con consultas y organizar
scripts. El alcance y el estado de cada tarea se siguen en
[`backlog.json`](backlog.json).

## Stack tecnológico

| Área | Tecnología |
|---|---|
| Aplicación de escritorio | [Tauri 2](https://tauri.app/) |
| Backend y lógica de acceso a datos | Rust, edición 2024 |
| Interfaz | Svelte 5 y TypeScript |
| Herramientas de frontend | Vite y npm |
| SQLite | `rusqlite` |
| MySQL y MariaDB | crate `mysql` |
| Redis | crate `redis` |
| Scripts Python | Proceso externo `python3` |

Las decisiones de arquitectura y sus motivos están documentadas en los
[ADR de `docs/`](docs/), empezando por
[ADR-001: stack y decisiones de producto](docs/adr-001-stack.md).

## Desarrollo asistido por agentes

El proyecto utiliza un harness multiagente definido en
[`.opencode/agents/`](.opencode/agents/). Cada agente tiene una responsabilidad
concreta:

| Agente | Responsabilidad |
|---|---|
| `pm` | Prioriza el trabajo, mantiene el backlog y coordina las tareas. |
| `desarrollador` | Implementa las tareas aceptadas y entrega cambios verificables. |
| `tester` | Comprueba los criterios de aceptación y ejecuta las pruebas. |
| `reviewer` | Revisa los cambios de forma independiente y no modifica código. |
| `git-manager` | Se ocupa de la integración y de las operaciones del repositorio. |
| `meta` | Mantiene el harness, la configuración y las definiciones de agentes. |

El flujo habitual es planificación, implementación, pruebas y revisión; no todas
las tareas necesitan la intervención de todos los agentes. El backlog del
repositorio es la referencia para el seguimiento del trabajo.

## Requisitos para desarrollo

Para ejecutar el proyecto en Linux se necesitan:

- Rust y Cargo.
- Node.js **22.18 o posterior** y npm.
- Las dependencias del sistema de Tauri para Linux, entre ellas WebKitGTK,
  GTK, Ayatana AppIndicator, librsvg y `patchelf`.

Los nombres de paquetes pueden variar según la distribución. Consulta la
[documentación de Tauri para Linux](https://v2.tauri.app/start/prerequisites/)
para instalar los requisitos correspondientes a tu sistema.

## Ejecutar en modo desarrollo

Desde la raíz del repositorio:

```sh
npm install
npm run tauri dev
```

Vite sirve la interfaz durante el desarrollo; por eso se inicia junto con la
ventana de Tauri mediante este comando.

## Comprobaciones

El repositorio incluye pruebas y verificaciones para Rust y el frontend:

```sh
cargo build
cargo test
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
npm test
npm run build
npm run check:ts
npm run check
```

## Licencia

Este proyecto se publica bajo la **Creative Commons
Attribution-NonCommercial-ShareAlike 4.0 International (CC BY-NC-SA
4.0)** — ver [`LICENSE`](LICENSE). En resumen:

- **Uso no comercial**: la licencia solo permite usar, copiar, modificar y
  distribuir el proyecto sin ánimo de lucro (no comercial).
- **Libre para modificar**: se pueden crear versiones derivadas, siempre
  sin fines comerciales.
- **Compartir igual (copyleft)**: cualquier versión derivada debe publicarse
  bajo los mismos términos (CC BY-NC-SA o una licencia compatible) y tampoco
  puede generar beneficio.
- **Atribución**: hay que citar la autoría original.

La licencia completa y vinculante está en [`LICENSE`](LICENSE).

## Trabajo pendiente

Kestrel todavía no es una versión estable ni una distribución lista para
usuarios finales. Quedan tareas de desarrollo y verificación, además de preparar
la publicación del repositorio y definir los aspectos necesarios para una
distribución pública. El estado vigente del trabajo está en
[`backlog.json`](backlog.json); las decisiones técnicas se registran en
[`docs/`](docs/).