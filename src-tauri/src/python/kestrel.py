"""Módulo auxiliar de Kestrel para scripts Python "serverless" (KES-12).

Permite que un script Python ejecutado desde la app acceda a las conexiones
configuradas en Kestrel sin levantar ningún servicio:

    import kestrel

    for c in kestrel.connections():
        print(c["name"], c["engine"])

    db = kestrel.sqlite("/ruta/a/mi.db")
    print(db.query("SELECT * FROM usuarios LIMIT 5"))
    db.execute("INSERT INTO usuarios (nombre) VALUES (?)", ("ana",))
    db.close()

    # Motores que requieren driver Python de terceros (ver alcance v1 abajo):
    # my = kestrel.mysql("127.0.0.1", 3306, "root", "secreto", "mibd")
    # rd = kestrel.redis("127.0.0.1", 6379, None, 0)

El fichero de configuración se lee de la variable de entorno ``KESTREL_CONFIG``:
la app resuelve la ruta UNA sola vez en Rust (`config::kestrel_config_dir()`,
que honra ``KESTREL_CONFIG_DIR`` → ``XDG_CONFIG_HOME`` → ``~/.config/kestrel``;
ver KES-3 / KES-17) y se la pasa al subproceso. Si kestrel.py se usa
*standalone* (fuera de la app) sin ``KESTREL_CONFIG``, se aplica
``_default_config_path()``, espejo del mismo orden de resolución:

    {"version": 1, "connections": [{"id", "name", "engine",
      "host", "port", "username", "password", "database", "path"}]}

Alcance v1 (ADR-003):

- SQLite:  driver ``sqlite3`` de la stdlib → funciona siempre.
- MySQL/MariaDB: driver opcional ``mysql-connector-python`` (NO es stdlib).
  Si no está instalado, la llamada falla con un mensaje claro.
- Redis: driver opcional ``redis-py`` (NO es stdlib). Igual que MySQL.

Forma de los resultados (consistente con ``QueryResult`` de Kestrel):

    {"columns": [..], "rows": [[..]], "affected_rows": n}

Seguridad: en v1 las credenciales viajan en claro en el config (KES-13
pendiente). No imprimas contraseñas en logs ni las incluyas en consultas.
"""

from __future__ import annotations

import json
import os
import shlex
import sqlite3
import tempfile

__all__ = [
    "config_path",
    "connections",
    "find_connection",
    "connect",
    "sqlite",
    "mysql",
    "redis",
]

# Mensajes de error para motores cuyo driver Python no es stdlib (v1).
_MSG_MYSQL = (
    "motor mysql/mariadb no disponible: instala el driver Python "
    "'mysql-connector-python' (pip install mysql-connector-python) "
    "para usar este motor"
)
_MSG_REDIS = (
    "motor redis no disponible: instala el driver Python 'redis-py' "
    "(pip install redis) para usar este motor"
)


def _default_config_path() -> str:
    """Camino por defecto al config, espejo de `config::kestrel_config_dir()`
    de Kestrel (KES-3 / KES-17): `KESTREL_CONFIG_DIR` → `XDG_CONFIG_HOME` →
    `HOME/.config/kestrel`; último recurso, el directorio temporal del SO
    (solo si ni XDG ni HOME existen, p.ej. sandboxes sin home).

    Este fallback **solo** se consulta cuando kestrel.py se usa standalone
    (fuera de la app): el runner de Kestrel resuelve la ruta UNA sola vez en
    Rust (fuente única, ver `config::kestrel_config_dir`) y la pasa al
    subproceso por la env `KESTREL_CONFIG`, así que en la app `config_path()`
    siempre devuelve el valor inyectado y esta función no llega a ejecutarse.
    """
    override_dir = os.environ.get("KESTREL_CONFIG_DIR")
    if override_dir:
        return os.path.join(override_dir, "connections.json")
    xdg = os.environ.get("XDG_CONFIG_HOME")
    if xdg:
        return os.path.join(xdg, "kestrel", "connections.json")
    home = os.environ.get("HOME")
    if home:
        return os.path.join(home, ".config", "kestrel", "connections.json")
    return os.path.join(tempfile.gettempdir(), "kestrel", "connections.json")


def config_path() -> str:
    """Camino al fichero de config de conexiones.

    La app resuelve la ruta (contrato KES-3) y la inyecta por la env
    ``KESTREL_CONFIG``: ese valor manda. Sin ``KESTREL_CONFIG`` (uso
    standalone de kestrel.py) se aplica ``_default_config_path()``, espejo
    del mismo orden de resolución del runner (ver arriba).
    """
    return os.environ.get("KESTREL_CONFIG", _default_config_path())


def _load_config() -> dict:
    path = config_path()
    try:
        with open(path, "r", encoding="utf-8") as fh:
            data = json.load(fh)
    except FileNotFoundError:
        raise RuntimeError(
            f"no se encontró el config de conexiones ({path}). "
            "Crea al menos una conexión en Kestrel o define KESTREL_CONFIG."
        )
    except json.JSONDecodeError as exc:
        raise RuntimeError(f"el config de conexiones ({path}) no es JSON válido: {exc}")
    return data


def connections() -> list[dict]:
    """Lista de conexiones configuradas (dicts con el contrato de KES-3)."""
    return list(_load_config().get("connections", []))


def find_connection(name_or_id: str) -> dict:
    """Busca una conexión por id o por name. Lanza RuntimeError si no existe."""
    for conn in connections():
        if conn.get("id") == name_or_id or conn.get("name") == name_or_id:
            return conn
    raise RuntimeError(f"no hay ninguna conexión con id/name {name_or_id!r}")


def connect(conn: dict):
    """Conecta según un dict del config: despacha por 'engine'."""
    engine = conn.get("engine")
    if engine is None:
        raise ValueError(f"la conexión {conn.get('name')!r} no tiene 'engine'")
    if engine == "sqlite":
        return sqlite(conn.get("path"))
    if engine in ("mysql", "mariadb"):
        return mysql(
            host=conn.get("host") or "127.0.0.1",
            port=int(conn.get("port") or 3306),
            user=conn.get("username"),
            password=conn.get("password"),
            database=conn.get("database"),
        )
    if engine == "redis":
        return redis(
            host=conn.get("host") or "127.0.0.1",
            port=int(conn.get("port") or 6379),
            password=conn.get("password"),
            db=int(conn.get("database") or 0),
        )
    raise ValueError(f"motor desconocido: {engine!r}")


# ---------------------------------------------------------------------------
# SQLite (stdlib) — funcional en v1
# ---------------------------------------------------------------------------

class _Sqlite:
    """Helper de consulta sobre una base SQLite (driver stdlib ``sqlite3``)."""

    def __init__(self, path: str | None):
        if not path:
            raise ValueError("kestrel.sqlite(path): 'path' es obligatorio")
        self._db = sqlite3.connect(path)
        self.path = path

    def query(self, sql: str, params: tuple | list | None = None):
        """Ejecuta SQL y devuelve {"columns", "rows", "affected_rows"}."""
        cur = self._db.execute(sql, params or ())
        if cur.description is None:
            # DML/DDL: sin columnas → filas afectadas.
            self._db.commit()
            return {"columns": [], "rows": [], "affected_rows": max(cur.rowcount, 0)}
        rows = cur.fetchall()
        return {
            "columns": [d[0] for d in cur.description],
            "rows": [list(r) for r in rows],
            "affected_rows": 0,
        }

    def execute(self, sql: str, params: tuple | list | None = None):
        """Alias de query para DML/DDL (devuelve filas afectadas)."""
        return self.query(sql, params)

    def close(self) -> None:
        self._db.close()

    def __enter__(self) -> "_Sqlite":
        return self

    def __exit__(self, *exc) -> None:
        self.close()


def sqlite(path: str | None):
    """Abre una base SQLite local (``sqlite3``, stdlib)."""
    return _Sqlite(path)


# ---------------------------------------------------------------------------
# MySQL / MariaDB (driver opcional) e Redis (driver opcional) — v1
# ---------------------------------------------------------------------------

class _MySql:
    """Helper mínimo MySQL/MariaDB. Requiere ``mysql-connector-python``."""

    def __init__(self, host, port, user, password, database):
        try:
            import mysql.connector  # noqa: PLC0415  (import opcional)
        except ImportError as exc:
            raise RuntimeError(_MSG_MYSQL) from exc
        self._db = mysql.connector.connect(
            host=host, port=port, user=user, password=password, database=database
        )

    def query(self, sql: str, params: tuple | list | None = None):
        cur = self._db.cursor(buffered=True)
        try:
            cur.execute(sql, params or ())
            if cur.description is None:
                self._db.commit()
                return {"columns": [], "rows": [], "affected_rows": max(cur.rowcount, 0)}
            rows = cur.fetchall()
            return {
                "columns": [d[0] for d in cur.description],
                "rows": [list(r) for r in rows],
                "affected_rows": 0,
            }
        finally:
            cur.close()

    def execute(self, sql: str, params: tuple | list | None = None):
        return self.query(sql, params)

    def close(self) -> None:
        if getattr(self, "_db", None) is not None:
            self._db.close()

    def __enter__(self) -> "_MySql":
        return self

    def __exit__(self, *exc) -> None:
        self.close()


def mysql(host="127.0.0.1", port=3306, user=None, password=None, database=None):
    """Conecta a MySQL/MariaDB. Requiere ``mysql-connector-python`` (opcional v1)."""
    return _MySql(host=host, port=int(port), user=user, password=password, database=database)


class _Redis:
    """Helper mínimo Redis. Requiere ``redis-py`` (driver opcional)."""

    def __init__(self, host, port, password, db):
        try:
            import redis as _redis  # noqa: PLC0415  (import opcional)
        except ImportError as exc:
            raise RuntimeError(_MSG_REDIS) from exc
        self._client = _redis.Redis(
            host=host, port=int(port), password=password, db=int(db), decode_responses=True
        )

    def query(self, command: str):
        """Ejecuta un comando Redis arbitrario: ``query("SET k 1")``.

        Los argumentos se separan como en una shell (shlex). Devuelve la
        representación textual de la respuesta.
        """
        parts = shlex.split(command)
        if not parts:
            raise ValueError("comando redis vacío")
        return repr(self._client.execute_command(*parts))

    def close(self) -> None:
        if getattr(self, "_client", None) is not None:
            self._client.close()


def redis(host="127.0.0.1", port=6379, password=None, db=0):
    """Conecta a Redis. Requiere ``redis-py`` (opcional v1)."""
    return _Redis(host=host, port=port, password=password, db=db)