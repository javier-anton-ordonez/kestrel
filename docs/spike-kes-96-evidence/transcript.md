# KES-96 — transcript de la prueba real (2026-12-12)

Maquina: Arch Linux, Node v26.14.0, Go 1.27.4, gcc, sqlite3 CLI 3.54.1.
La red se uso solo en la fase de instalacion; **todas las sesiones LSP de las
secciones 3-4 son 100 % locales** (proceso hijo + fichero SQLite local).

## 1. Instalacion de candidatos

### sql-language-server (npm, alternativo)

```
$ npm i --prefix "$HOME/.local" sql-language-server
npm warn deprecated rimraf@3.0.2 ...
npm warn install-scripts 1 package had install scripts blocked ...
npm warn install-scripts   sqlite3@5.1.7 (install: prebuild-install -r napi || node-gyp rebuild)
added 695 packages in 21s
```

Arranque roto en una instalacion limpia (rot de dependencias: `^3.15.3` flota a
`vscode-languageserver-protocol@3.18.7`, que ya no exporta la subruta
`./lib/common/protocol` que el binario require):

```
$ ~/.local/node_modules/.bin/sql-language-server --version
Error [ERR_PACKAGE_PATH_NOT_EXPORTED]: Package subpath './lib/common/protocol' is not defined by "exports"
    at packageExportsResolve (node:internal/modules/esm/resolve:...)
Node.js v26.14.0
```

Parche de la spike (fijar el protocolo a la version sin `exports`):

```
$ npm i --prefix "$HOME/.local" vscode-languageserver-protocol@3.16.0
$ npm install-scripts approve sqlite3      # en $HOME/.local
$ npm rebuild sqlite3                      # en $HOME/.local
$ ~/.local/node_modules/.bin/sql-language-server --version
1.7.1
$ node -e "require('/home/javier/.local/node_modules/sqlite3')"
sqlite3 native ok, VERSION 3.44.2
```

### sqls (go install, elegido)

```
$ TMPDIR="$PWD/target/tmp" go install github.com/sqls-server/sqls@latest
go: downloading github.com/jackc/pgservicefile ...
go: downloading github.com/mattn/go-isatty v0.0.22 ...
$ ls -la ~/go/bin/sqls
-rwxr-xr-x 1 javier javier 43732360 dic 12 11:39 /home/javier/go/bin/sqls
$ ~/go/bin/sqls --version
sqls version Version:0.2.48, Revision:HEAD
```

## 2. Fixture SQLite

```
$ sqlite3 /tmp/opencode/kes96-spike/fixture.db "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, email TEXT, age INTEGER); CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER, total REAL); INSERT INTO users (id,name,email,age) VALUES (1,'ana','ana@example.com',34),(2,'luis','luis@example.com',41); INSERT INTO orders (id,user_id,total) VALUES (1,1,19.99),(2,2,5.5);"
$ printf '%s' '{"name":"kes96","adapter":"sqlite3","filename":"/tmp/opencode/kes96-spike/fixture.db"}' > /tmp/opencode/kes96-spike/.sqllsrc.json
$ printf '%s\n' 'connections:' '  - alias: kes96' '    driver: sqlite3' '    dataSourceName: /tmp/opencode/kes96-spike/fixture.db' > /tmp/opencode/kes96-spike/sqls.yml
$ sqlite3 /tmp/opencode/kes96-spike/fixture.db ".tables"
orders     users
```

## 3. sqls — sesion LSP real (initialize + didOpen + textDocument/completion)

Driver: `node docs/spike-kes-96-evidence/probe.ts "$HOME/go/bin/sqls"
'["-config","/tmp/opencode/kes96-spike/sqls.yml"]' <sql> <offset>
/tmp/opencode/kes96-spike` (mismo cliente stdio para todos los escenarios; el
adaptador `serverCompletions` importado es el de produccion,
`src/lib/lspCompletion.ts`).

### 3.1 `SELECT * FROM ` (offset 14) — tablas

```
[server stderr] 2026/12/12 11:41:05 sqls: reading on stdin, writing on stdout
2026/12/12 11:41:05 db worker: start
[server stderr] 2026/12/12 11:41:05 db worker: Update db cache primary complete
initialize: capabilities = {"textDocumentSync":1,"hoverProvider":true,"completionProvider":{"triggerCharacters":["(","."]},"signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":["(",","]},"definitionProvider":true,"codeActionProvider":true,"documentFormattingProvider":true,"documentRangeFormattingProvider":true,"renameProvider":true}
[server stderr] 2026/12/12 11:41:05 db worker: Update db cache secondary complete
== completion at offset 14 of "SELECT * FROM "
raw result: [{"label":"orders","kind":7,"detail":"table","documentation":{"kind":"markdown","value":"# `orders` table\n\n\n| Name&nbsp;&nbsp; | Type&nbsp;&nbsp; | Primary&nbsp;key&nbsp;&nbsp; | Default&nbsp;&nbsp; | Extra&nbsp;&nbsp; |\n| :--------------- | :--------------- | :---------------------- | :------------------ | :---------------- |\n| `id` | `INTEGER` | `YES` | `-` |  |\n| `user_id` | `INTEGER` | `NO` | `-` |  |\n| `total` | `REAL` | `NO` | `-` |  |\n"},"sortText":"1orders"},{"label":"users","kind":7,"detail":"table","documentation":{"kind":"markdown","value":"# `users` table\n\n\n| Name&nbsp;&nbsp; | Type&nbsp;&nbsp; | Primary&nbsp;key&nbsp;&nbsp; | Default&nbsp;&nbsp; | Extra&nbsp;&nbsp; |\n| :--------------- | :--------------- | :---------------------- | :------------------ | :---------------- |\n| `id` | `INTEGER` | `YES` | `-` |  |\n| `name` | `TEXT` | `NO` | `-` |  |\n| `email` | `T …
popup offers (2):
  - orders [helper] — table
  - users [helper] — table

[server stderr] 2026/12/12 11:41:07 db worker: done
```

### 3.2 `SELECT  FROM users` (offset 7) — lista del SELECT, el caso KES-91

```
[server stderr] 2026/12/12 11:41:07 sqls: reading on stdin, writing on stdout
2026/12/12 11:41:07 db worker: start
[server stderr] 2026/12/12 11:41:07 db worker: Update db cache primary complete
initialize: capabilities = {"textDocumentSync":1,"hoverProvider":true,"completionProvider":{"triggerCharacters":["(","."]},"signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":["(",","]},"definitionProvider":true,"codeActionProvider":true,"documentFormattingProvider":true,"documentRangeFormattingProvider":true,"renameProvider":true}
[server stderr] 2026/12/12 11:41:07 db worker: Update db cache secondary complete
== completion at offset 7 of "SELECT  FROM users"
raw result: [{"label":"id","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`id` column\n\n`INTEGER` PRIMARY KEY\n"},"sortText":"0id"},{"label":"name","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`name` column\n\n`TEXT`\n"},"sortText":"0name"},{"label":"email","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`email` column\n\n`TEXT`\n"},"sortText":"0email"},{"label":"age","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`age` column\n\n`INTEGER`\n"},"sortText":"0age"},{"label":"users","kind":7,"detail":"referenced table","documentation":{"kind":"markdown","value":"# `users` table\n\n\n| Name&nbsp;&nbsp; | Type&nbsp;&nbsp; | Primary&nbsp;key&nbsp;&nbsp; | Default&nbsp;&nbsp; | Extra&nbsp;&nbsp; |\n| :--------------- | : …
popup offers (6):
  - id [member] — column from "users"
  - name [member] — column from "users"
  - email [member] — column from "users"
  - age [member] — column from "users"
  - users [helper] — referenced table
  - orders [helper] — table

[server stderr] 2026/12/12 11:41:08 db worker: done
```

### 3.3 `SELECT * FROM users WHERE ` (offset 26) — columnas en WHERE

```
[server stderr] 2026/12/12 11:41:09 sqls: reading on stdin, writing on stdout
2026/12/12 11:41:09 db worker: start
2026/12/12 11:41:09 db worker: Update db cache primary complete
[server stderr] 2026/12/12 11:41:09 db worker: Update db cache secondary complete
initialize: capabilities = {"textDocumentSync":1,"hoverProvider":true,"completionProvider":{"triggerCharacters":["(","."]},"signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":["(",","]},"definitionProvider":true,"codeActionProvider":true,"documentFormattingProvider":true,"documentRangeFormattingProvider":true,"renameProvider":true}
== completion at offset 26 of "SELECT * FROM users WHERE "
raw result: [{"label":"id","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`id` column\n\n`INTEGER` PRIMARY KEY\n"},"sortText":"0id"},{"label":"name","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`name` column\n\n`TEXT`\n"},"sortText":"0name"},{"label":"email","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`email` column\n\n`TEXT`\n"},"sortText":"0email"},{"label":"age","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`age` column\n\n`INTEGER`\n"},"sortText":"0age"},{"label":"users","kind":7,"detail":"referenced table","documentation":{"kind":"markdown","value":"# `users` table\n\n\n| Name&nbsp;&nbsp; | Type&nbsp;&nbsp; | Primary&nbsp;key&nbsp;&nbsp; | Default&nbsp;&nbsp; | Extra&nbsp;&nbsp; |\n| :--------------- | : …
popup offers (6):
  - id [member] — column from "users"
  - name [member] — column from "users"
  - email [member] — column from "users"
  - age [member] — column from "users"
  - users [helper] — referenced table
  - orders [helper] — table

[server stderr] 2026/12/12 11:41:10 db worker: done
```

### 3.4 `SELECT * FROM users WHERE ag` (offset 27) — prefijo parcial

```
[server stderr] 2026/12/12 11:41:11 sqls: reading on stdin, writing on stdout
[server stderr] 2026/12/12 11:41:11 db worker: start
[server stderr] 2026/12/12 11:41:11 db worker: Update db cache primary complete
initialize: capabilities = {"textDocumentSync":1,"hoverProvider":true,"completionProvider":{"triggerCharacters":["(","."]},"signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":["(",","]},"definitionProvider":true,"codeActionProvider":true,"documentFormattingProvider":true,"documentRangeFormattingProvider":true,"renameProvider":true}
[server stderr] 2026/12/12 11:41:11 db worker: Update db cache secondary complete
== completion at offset 27 of "SELECT * FROM users WHERE ag"
raw result: [{"label":"age","kind":5,"detail":"column from \"users\"","documentation":{"kind":"markdown","value":"`users`.`age` column\n\n`INTEGER`\n"},"sortText":"0age"}]
popup offers (1):
  - age [member] — column from "users"

[server stderr] 2026/12/12 11:41:12 db worker: done
```

## 4. sql-language-server 1.7.1 — sesion LSP real (comparacion)

### 4.1 `SELECT * FROM ` (offset 14)

```
initialize: capabilities = {"textDocumentSync":1,"completionProvider":{"resolveProvider":true,"triggerCharacters":["."]},"renameProvider":true,"codeActionProvider":true,"executeCommandProvider":{"commands":["sqlLanguageServer.switchDatabaseConnection","sqlLanguageServer.fixAllFixableProblems"]}}
== completion at offset 14 of "SELECT * FROM "
raw result: [{"label":"--","kind":1,"detail":"keyword"},{"label":"/*","kind":1,"detail":"keyword"},{"label":"WITH","kind":1,"detail":"keyword"},{"label":"SELECT","kind":1,"detail":"keyword"},{"label":"(","kind":1,"detail":"keyword"},{"label":"users","detail":"table ","kind":5,"insertText":"users AS use"},{"label":"orders","detail":"table ","kind":5,"insertText":"orders AS ord"}]
popup offers (7):
  - -- [helper] — keyword
  - /* [helper] — keyword
  - WITH [helper] — keyword
  - SELECT [helper] — keyword
  - ( [helper] — keyword
  - users [member] — table 
  - orders [member] — table
```

### 4.2 `SELECT * FROM users WHERE ` (offset 26) — sin columnas

```
initialize: capabilities = {"textDocumentSync":1,"completionProvider":{"resolveProvider":true,"triggerCharacters":["."]},"renameProvider":true,"codeActionProvider":true,"executeCommandProvider":{"commands":["sqlLanguageServer.switchDatabaseConnection","sqlLanguageServer.fixAllFixableProblems"]}}
== completion at offset 26 of "SELECT * FROM users WHERE "
raw result: [{"label":"Select all columns from users","insertText":"users.id,\nusers.name,\nusers.email,\nusers.age","filterText":"Select all columns from users","detail":"utility","kind":23},{"label":"--","kind":1,"detail":"keyword"},{"label":"/*","kind":1,"detail":"keyword"},{"label":"NOT","kind":1,"detail":"keyword"},{"label":"!","kind":1,"detail":"keyword"},{"label":"TRUE","kind":1,"detail":"keyword"},{"label":"FALSE","kind":1,"detail":"keyword"},{"label":"NULL","kind":1,"detail":"keyword"},{"label":"CAST","kind":1,"detail":"keyword"},{"label":"(","kind":1,"detail":"keyword"},{"label":"WITH","kind":1,"detail":"keyword"},{"label":"SELECT","kind":1,"detail":"keyword"},{"label":"users","detail":"table ","kind":5,"insertText":"users AS use"},{"label":"orders","detail":"table ","kind":5,"insertText":"orders AS ord"}]
popup offers (14):
  - Select all columns from users [member] — utility
  - -- [helper] — keyword
  - /* [helper] — keyword
  - NOT [helper] — keyword
  - ! [helper] — keyword
  - TRUE [helper] — keyword
  - FALSE [helper] — keyword
  - NULL [helper] — keyword
  - CAST [helper] — keyword
  - ( [helper] — keyword
  - WITH [helper] — keyword
  - SELECT [helper] — keyword
  - users [member] — table 
  - orders [member] — table
```

## 5. Lectura de la sesion

- Ambos candidatos hablan el mismo ciclo que ya implementa el backend
  (ADR-014): `initialize` → `initialized` → `textDocument/didOpen` →
  `textDocument/completion` sobre stdio; ninguno pidio red.
- **sqls** responde con las tablas despues de `FROM`, con las **columnas de
  `users` en la lista del SELECT** y en `WHERE`, y con el filtrado por prefijo
  (`WHERE ag` → `age`). El `kind` LSP se traduce con las reglas actuales del
  adaptador: columnas (kind 5) → `member`, tablas (kind 7) → `helper`.
- **sql-language-server 1.7.1** solo ofrece palabras clave genericas y
  tablas; **no ofrece columnas** en WHERE ni en la lista del SELECT (el parser
  de contexto que arreglaria esto esta commiteado en `release` desde
  2026-09-27 pero **sin publicar**: el ultimo npm sigue siendo 1.7.1 de
  2024-11-14; la ultima Release de GitHub es v1.7.0 de 2023 sin assets y el tag v1.7.1 (2024-11-14) existe sin Release asociada).
