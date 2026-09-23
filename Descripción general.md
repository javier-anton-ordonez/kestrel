<img src="https://r2cdn.perplexity.ai/pplx-full-logo-primary-dark%402x.png" style="height:64px;margin-right:32px"/>

## Descripción general

La aplicación mostrada es un cliente de bases de datos de escritorio moderno, visualmente inspirado en DB Pro. Su objetivo es permitir que un desarrollador conecte bases de datos locales o remotas, explore su estructura, consulte datos mediante SQL, edite registros, visualice relaciones y gestione varias conexiones desde una interfaz oscura, limpia y muy orientada a productividad.

DB Pro se presenta como una herramienta multiplataforma para consultar, explorar y administrar bases de datos. Incluye navegador de datos, editor SQL, explorador visual del esquema, historial de consultas, exportación e importación, conexiones seguras mediante SSH y asistencia de IA opcional. También admite distintos motores, como PostgreSQL, MySQL, SQLite, MongoDB, Redis, SQL Server y varios proveedores gestionados.[^1_1][^1_2][^1_3]

## Pantalla principal

La pantalla inicial utiliza una interfaz de escritorio de estilo oscuro y minimalista.

- El fondo es casi negro, con una cuadrícula muy sutil formada por líneas horizontales y verticales de color gris oscuro.
- En la parte superior izquierda aparece una barra de menú clásica con las opciones `File`, `Edit`, `View` y `Help`.
- En la esquina superior derecha están los controles de ventana: minimizar, maximizar o restaurar y cerrar.
- Cerca de la esquina superior derecha hay un botón de configuración representado por un engranaje.
- A su derecha aparece un avatar circular pequeño de color verde con la inicial del usuario.
- El contenido principal está centrado horizontalmente.
- En la parte superior central aparece el logotipo de la aplicación: un icono cuadrado con bordes redondeados, fondo degradado gris oscuro y un símbolo geométrico blanco parecido a una letra `D` formada por bloques.
- Debajo del logotipo se muestra discretamente el texto de versión, por ejemplo `Version 2.6.8`.

La composición tiene mucho espacio vacío. La aplicación no intenta mostrar información innecesaria: prioriza una sensación de calma, orden y concentración.

## Buscador central

Debajo del logotipo hay un buscador grande y horizontal.

Características visuales:

- Tiene aproximadamente entre 500 y 600 píxeles de ancho.
- El fondo es gris muy oscuro, ligeramente más claro que el fondo general.
- Los bordes son redondeados.
- Tiene un contorno fino y poco contrastado.
- A la izquierda aparece un icono de lupa.
- El texto de ayuda dice algo similar a:

```text
Search connections, pins, and recents...
```

- En el extremo derecho aparece una pequeña indicación de atajo de teclado:

```text
Ctrl K
```

Este buscador no sirve únicamente para buscar texto. Funciona como una barra de comandos global: permite localizar conexiones, tablas recientes, consultas guardadas, funciones de la aplicación y posiblemente ejecutar acciones mediante el teclado. DB Pro utiliza este tipo de barra para saltar rápidamente a tablas, consultas guardadas, conexiones y otras funciones.[^1_4]

## Sección de elementos recientes

Debajo del buscador aparece el título:

```text
Recents
```

El título está alineado a la izquierda con una tipografía sans-serif blanca o gris clara, de peso seminegrita.

Debajo se muestran varias tarjetas pequeñas en una fila horizontal. Cada tarjeta representa un elemento abierto recientemente:

- Una consulta guardada.
- Una conexión de base de datos.
- Una tabla.
- Otra tabla relacionada.
- Un recurso utilizado recientemente.

Las tarjetas tienen las siguientes características:

- Fondo gris oscuro.
- Bordes redondeados.
- Contorno fino.
- Altura reducida, aproximadamente 28 o 30 píxeles.
- Icono pequeño a la izquierda.
- Texto corto y truncado con puntos suspensivos cuando es demasiado largo.
- Estado visual discreto, sin colores intensos salvo en los iconos.

Un ejemplo de tarjeta visible es:

```text
Sample: Export orders by sta...
```

Otra tarjeta puede mostrar:

```text
Demo Database
```

Y otras:

```text
users
user_skills
skills
```

Las tablas utilizan un icono pequeño verde con forma de cuadrícula. Las consultas pueden utilizar un icono de nodos conectados o líneas enlazadas. Las conexiones tienen un icono relacionado con el motor de base de datos.

El diseño debe conservar la sensación de una fila compacta de accesos rápidos, no de una galería de tarjetas grandes.

## Conexiones guardadas

Más abajo aparece el título:

```text
Saved Connections
```

A la misma altura, hacia la derecha, se muestran dos controles:

### Botón Import / Export

Es un botón gris oscuro, alargado y redondeado, con el texto:

```text
Import / Export
```

A la derecha tiene una pequeña flecha hacia abajo, indicando que abre un menú desplegable.

Su función puede ser importar o exportar configuraciones de conexiones, consultas, espacios de trabajo u otros datos de la aplicación.

### Botón New

A la derecha aparece un botón azul brillante con el texto:

```text
New
```

y un símbolo `+`.

Este es el control principal para crear una nueva conexión. El azul es el color de énfasis de la interfaz: se usa para acciones importantes, como crear, ejecutar o confirmar.

## Filtros de conexiones

Debajo del título de conexiones se encuentra una pequeña barra de filtros:

- Un botón circular o pastilla blanca con el texto `All`.
- Un icono de carpeta seguido de `New folder`.

El botón `All` está seleccionado y tiene fondo blanco, con texto negro. El resto del entorno utiliza tonos oscuros, por lo que este botón destaca claramente.

La opción `New folder` permite organizar las conexiones en carpetas. El sistema también puede permitir etiquetar tablas o conexiones con etiquetas como `production`, `analytics` o `deprecated`, sin modificar el esquema real de la base de datos.[^1_4]

## Tarjetas de conexiones

Las conexiones guardadas se muestran en una cuadrícula horizontal de tarjetas grandes. En la captura aparecen cuatro tarjetas.

Cada tarjeta tiene:

- Fondo gris oscuro.
- Bordes suavemente redondeados.
- Contorno gris tenue.
- Un icono cuadrado de color a la izquierda.
- El nombre de la conexión en texto blanco.
- Una segunda línea con información resumida del motor y del host.
- Mucho espacio horizontal para que la tarjeta parezca cómoda y fácil de identificar.

Ejemplos visibles:

```text
Emprende
mysql • localhost
```

```text
sqlite3
sqlite • /home/javier/Documentos/...
```

```text
Botarium
mariadb • localhost
```

```text
Demo Database
sqlite • localhost
```

Los nombres se muestran con una tipografía clara y compacta. El tipo de base de datos y la dirección aparecen debajo en un tamaño de letra menor y con color gris.

Los iconos de las conexiones utilizan colores diferentes:

- MySQL: icono naranja.
- SQLite: icono azul claro.
- MariaDB: icono azul verdoso.
- Otros motores: colores propios para facilitar la identificación rápida.

La tarjeta completa funciona como un botón. Al hacer clic, se abre el espacio de trabajo de esa conexión.

## Estilo visual

La estética general puede describirse como:

- Dark mode profesional.
- Minimalismo técnico.
- Apariencia de aplicación nativa de escritorio.
- Inspiración en herramientas de desarrollo modernas.
- Alta densidad funcional, pero con mucho espacio negativo.
- Contraste moderado para evitar una apariencia agresiva.
- Bordes finos, esquinas redondeadas y sombras casi imperceptibles.
- Tipografía sans-serif moderna.
- Iconos lineales o geométricos.
- Un único color de énfasis fuerte: azul eléctrico.
- Verde para elementos asociados con tablas, estado conectado o usuario.
- Gris para elementos secundarios.
- Fondo casi negro con una cuadrícula decorativa muy sutil.

No debe parecer un panel administrativo web tradicional. Debe parecer una aplicación profesional para desarrolladores, similar a un editor de código, una herramienta de bases de datos y un explorador de proyectos combinados.

## Vista de base de datos

Al abrir una conexión, la interfaz cambia a un espacio de trabajo dividido en varias áreas.

### Barra lateral izquierda

La barra lateral ocupa aproximadamente entre 280 y 330 píxeles de ancho.

En la parte superior muestra:

- El icono de la conexión.
- El nombre de la base de datos, por ejemplo `Demo Database`.
- Una flecha desplegable para cambiar de conexión o abrir opciones.

Debajo aparece una sección llamada:

```text
Tables
```

A la derecha de esta sección hay varios iconos:

- Actualizar.
- Crear o añadir.
- Buscar.

También puede haber botones para cambiar la forma de ordenar o agrupar las tablas.

La lista contiene tablas como:

```text
categories
customers
order_items
orders
products
reviews
stores
```

Cada tabla aparece en una fila compacta con:

- Una flecha para expandir.
- Un pequeño icono de tabla.
- El nombre de la tabla.
- Fondo ligeramente resaltado cuando está seleccionada.

La barra lateral utiliza colores muy discretos. La tabla activa tiene un fondo gris algo más claro, pero no un color azul intenso.

### Barra superior del espacio de trabajo

En la parte superior se encuentra una barra horizontal.

Incluye:

- Un selector o botón con el texto `SQL Query`.
- Un buscador global con el texto:

```text
Search or run commands...
```

- Un atajo de teclado, como `Ctrl K` o `⌘ K`.
- A la derecha, un indicador de cambios pendientes:

```text
Changes 0
```

- Iconos para historial, sincronización, diagrama, configuración u otras acciones.
- El botón para cambiar de conexión o volver a la vista anterior.

La barra superior mantiene el mismo estilo oscuro, con divisores finos y controles compactos.

## Pestañas de trabajo

La aplicación usa pestañas para permitir trabajar con varias tablas, consultas y diagramas al mismo tiempo.

Ejemplos de pestañas:

```text
Sample: Export orders by status
categories
```

En otra captura aparecen:

```text
order_items
products
Diagram: demo
Query #1
```

Cada pestaña tiene:

- Un icono que indica el tipo de contenido.
- El nombre del recurso.
- Una `x` para cerrarla.
- Un fondo ligeramente diferente cuando está activa.
- Un pequeño punto cuando contiene cambios no guardados.

El usuario puede tener abiertas simultáneamente tablas, consultas SQL, diagramas de relaciones y otras vistas sin perder el estado de cada una. DB Pro destaca precisamente el trabajo con múltiples pestañas y contextos de forma simultánea.[^1_4]

## Navegador de datos

La vista de tabla se parece a una hoja de cálculo técnica.

En la parte superior del contenido se encuentra una barra de acciones con:

- Botón azul `Insert`.
- Botón `Refresh`.
- Menú desplegable asociado a actualizar.
- Botón `Filter`.
- Indicador de ordenación, por ejemplo:

```text
Sorted by 1 rule
```

- Botón `Export`.
- Un selector de columnas o configuración de vista.
- Controles de paginación.
- Número de filas por página.

La tabla ocupa casi todo el espacio disponible.

### Tabla de datos

Cada columna tiene un encabezado oscuro y bien definido. Los encabezados pueden incluir:

- Icono del tipo de dato.
- Nombre de la columna.
- Indicador de clave primaria.
- Flecha de ordenación.
- Menú contextual.

Ejemplo de tabla `categories`:


| id | name | description | parent_id |
| :-- | :-- | :-- | :-- |
| 1 | Electronics | Electronic devices and accessories | NULL |
| 2 | Clothing | Apparel and fashion items | NULL |
| 3 | Books | Physical and digital books | NULL |
| 4 | Home \& Garden | Home decor and gardening supplies | NULL |
| 5 | Sports | Sports equipment and accessories | NULL |
| 6 | Smartphones | Mobile phones and accessories | 1 |

La primera columna contiene casillas de selección circulares o cuadradas para seleccionar filas.

Las celdas utilizan una tipografía monoespaciada o semimonoespaciada, adecuada para datos técnicos. Los valores `NULL` aparecen en un color gris menos intenso. Los valores normales son blancos o gris claro.

La cuadrícula tiene:

- Líneas horizontales y verticales finas.
- Filas de altura reducida.
- Separación clara entre columnas.
- Scroll vertical.
- Anchos de columna ajustables.
- Posibilidad de reordenar y ocultar columnas.
- Edición directa haciendo clic en una celda.

DB Pro utiliza un grid virtualizado para poder trabajar con grandes cantidades de filas sin perder fluidez. También permite filtrar, ordenar y editar registros directamente desde la tabla.[^1_5]

## Editor SQL

El editor SQL mantiene una estética cercana a un editor de código.

Características:

- Fondo negro o gris casi negro.
- Números de línea a la izquierda.
- Resaltado de sintaxis.
- Palabras reservadas en azul.
- Nombres de tablas y columnas en colores diferenciados.
- Texto blanco y gris.
- Cursor y selección con colores sutiles.
- Autocompletado contextual.
- Panel emergente para sugerir tablas, esquemas y columnas.

Un ejemplo visual de consulta sería:

```sql
SELECT *
FROM public.orders
WHERE status = 'completed';
```

Al escribir una consulta como:

```sql
SELECT * FROM
```

aparece un menú flotante de autocompletado con tablas del sistema y esquemas disponibles, por ejemplo:

```text
pg_amproc
pg_attrdef
pg_attribute

Schemas
information_schema
pg_catalog
pg_toast
public
```

El menú de autocompletado es un panel vertical oscuro, con bordes redondeados, sombra discreta y una barra de desplazamiento lateral.

El editor incorpora un botón azul grande:

```text
Run Query
```

junto con el icono de reproducción. También incluye botones para guardar la consulta, formatear SQL y abrir otras acciones.

DB Pro ofrece resaltado de sintaxis, autocompletado, múltiples consultas, atajos de teclado, ejecución simultánea y resultados en una cuadrícula ordenable.[^1_3]

## Diagrama del esquema

La aplicación incluye una vista visual del esquema de la base de datos.

Esta vista representa:

- Tablas como cajas rectangulares.
- Columnas dentro de cada caja.
- Claves primarias con iconos de llave.
- Claves externas con iconos de relación.
- Líneas que conectan las tablas.
- Diferentes tipos de datos escritos junto a las columnas.
- Zoom y desplazamiento libre.
- Posibilidad de reorganizar las tablas.

La estética del diagrama debe mantener el mismo tema oscuro:

- Fondo negro con cuadrícula.
- Cajas gris oscuro.
- Encabezados ligeramente más claros.
- Texto blanco y gris.
- Líneas de relación en gris, azul o verde.
- Colores de énfasis únicamente para relaciones seleccionadas.

El objetivo no es crear un diagrama decorativo, sino una herramienta para entender rápidamente la estructura, las relaciones, las claves y las dependencias de la base de datos. DB Pro incluye un explorador visual capaz de mostrar tablas, vistas, índices, restricciones y claves externas.[^1_3]

## Exportación e importación

La aplicación dispone de una vista específica para exportar datos.

En la parte superior aparece un panel o pestaña llamada:

```text
Export / Import
```

Incluye un botón azul con icono de descarga:

```text
Export 2 Tables
```

A su lado aparecen opciones de formato:

```text
CSV
JSON
SQL
```

También existe una casilla:

```text
Include schema
```

La interfaz se divide en dos partes:

- Panel izquierdo con las tablas seleccionadas.
- Panel derecho con una vista previa de los datos.

La vista previa puede mostrar datos en formato JSON, con indentación y colores para claves, cadenas, números y valores nulos.

Ejemplo:

```json
{
  "inventory": [
    {
      "id": 1,
      "product_id": 1,
      "warehouse_location": "Warehouse A - Bay 12",
      "quantity": 15,
      "last_restocked": "2024-12-01T00:00:00.000Z",
      "reorder_level": 5
    }
  ]
}
```

El flujo debe mostrar claramente qué tablas se exportarán, en qué formato y si se incluirá la estructura del esquema. DB Pro permite importar datos desde CSV y JSON y exportar tablas o resultados de consultas en varios formatos.[^1_2]

## Historial de consultas

La aplicación tiene una vista de historial de consultas ejecutadas.

La vista aparece como una tabla con columnas como:

```text
time
status
table
query
```

Cada fila representa una consulta ejecutada.

El estado se muestra mediante una etiqueta coloreada:

- Verde para `Success`.
- Rojo para `Error`.

Ejemplos:

```text
07/01/2026, 14:10:48   Success   categories   SELECT "id", ...
07/01/2026, 14:04:29   Success   orders       SELECT "id", ...
07/01/2026, 13:54:08   Error     sql_features SELECT * FROM ...
```

En la parte superior hay filtros:

```text
All
System
User
```

También puede haber un icono de papelera para borrar entradas seleccionadas.

El historial debe permitir:

- Buscar consultas anteriores.
- Filtrar por usuario o sistema.
- Ver el estado.
- Saber qué tabla se consultó.
- Reabrir y volver a ejecutar una consulta.
- Inspeccionar el error producido.

DB Pro guarda automáticamente el historial completo de consultas y permite buscarlo y reutilizar consultas anteriores.[^1_2][^1_3]

## Panel de inspección de registros

Al seleccionar una fila, puede abrirse un panel lateral denominado inspector.

Este panel muestra:

- El identificador del registro.
- Todos sus campos.
- Los tipos de datos.
- Relaciones con otras tablas.
- Claves externas.
- Metadatos.
- Valores completos que no caben en la cuadrícula.

El inspector no sustituye a la tabla: aparece como un panel lateral adicional, permitiendo revisar un registro con mucho detalle sin abandonar la vista principal.

DB Pro utiliza un inspector de registros para mostrar campos, relaciones y metadatos del registro seleccionado.[^1_2]

## Comportamiento de la IA

La IA debería estar integrada de forma discreta, sin dominar la interfaz.

Posibles funciones:

- Generar SQL a partir de una petición en lenguaje natural.
- Explicar una tabla o una relación.
- Describir qué hace una consulta.
- Detectar errores de sintaxis.
- Sugerir índices.
- Crear filtros.
- Generar consultas de análisis.
- Resumir los resultados.
- Crear un dashboard a partir de una petición.
- Explicar la estructura completa de la base de datos.

Ejemplos de peticiones:

```text
Show me the top five products by revenue this month.
```

```text
Explain the relationship between orders and order_items.
```

```text
Find customers who have not placed an order in the last 90 days.
```

La IA debe presentar siempre la consulta generada antes de ejecutarla. El usuario debe poder revisarla, editarla y confirmarla manualmente. Debe existir una indicación clara de que las operaciones que modifican datos requieren autorización.

DB Pro describe su asistencia de IA como opcional y orientada a generar consultas, crear dashboards y comprender las tablas usando lenguaje natural, manteniendo al usuario en control.[^1_2]

## Paleta de colores sugerida

```text
Fondo principal:       #111216
Fondo secundario:      #17181C
Fondo de paneles:      #1D1E23
Fondo de tarjetas:     #202126
Bordes:                #303238
Bordes suaves:         #25262B
Texto principal:       #F1F3F5
Texto secundario:      #A5A8AF
Texto apagado:         #686C75
Azul de acción:        #246BFD
Azul hover:            #347BFF
Verde de tablas:       #22C985
Verde de éxito:        #18B66A
Rojo de error:         #E5484D
Amarillo de advertencia: #E5A93D
```

Los colores deben utilizarse con moderación. La mayoría de la interfaz debe permanecer en tonos negros, grises y blancos. El azul debe reservarse para acciones principales y elementos seleccionados.

## Tipografía

Usa una fuente sans-serif moderna, como:

- Inter.
- Geist.
- SF Pro Display.
- IBM Plex Sans.
- Segoe UI.

Para consultas SQL y datos tabulares puede utilizarse:

- JetBrains Mono.
- IBM Plex Mono.
- SF Mono.
- Cascadia Code.

La jerarquía tipográfica debe ser discreta:

- Títulos principales: 15–18 píxeles.
- Texto normal: 13–14 píxeles.
- Texto secundario: 11–12 píxeles.
- Datos SQL y tablas: 12–13 píxeles.
- Atajos de teclado: 10–11 píxeles.


## Descripción lista para proporcionar a otro modelo

```text
Diseña una aplicación de escritorio para gestionar bases de datos, inspirada visualmente en DB Pro. La interfaz debe utilizar un tema oscuro profesional, minimalista y orientado a desarrolladores. El fondo principal debe ser casi negro, con una cuadrícula sutil de líneas gris oscuro. Usa una tipografía sans-serif moderna, bordes finos, esquinas redondeadas, espacios amplios y controles compactos.

La pantalla inicial debe tener un menú superior con File, Edit, View y Help. En el centro superior debe aparecer un logotipo cuadrado con bordes redondeados, fondo gris degradado y un símbolo geométrico blanco. Debajo debe mostrarse la versión de la aplicación. A continuación, coloca un buscador horizontal grande con icono de lupa, texto “Search connections, pins, and recents...” y el atajo “Ctrl K”.

Debajo del buscador incluye una sección “Recents” con varias tarjetas compactas para consultas, conexiones y tablas abiertas recientemente. Después crea una sección “Saved Connections”, con un botón gris “Import / Export” y un botón azul “New +”. Añade filtros “All” y “New folder”. Muestra las conexiones como tarjetas horizontales oscuras con un icono de motor de base de datos, el nombre de la conexión y una segunda línea con el tipo de motor y el host, por ejemplo “mysql • localhost”, “sqlite • localhost” o “mariadb • localhost”.

Al abrir una conexión, muestra una barra lateral izquierda con el nombre de la conexión, la sección Tables, botones para actualizar, añadir y buscar, y una lista compacta de tablas como categories, customers, orders, products y reviews. En el área principal usa pestañas para tablas, consultas SQL y diagramas.

La vista de tabla debe incluir una barra de acciones con los botones Insert, Refresh, Filter, Sorted by 1 rule y Export. Debe mostrar una cuadrícula de datos parecida a una hoja de cálculo, con encabezados oscuros, iconos de tipo de dato, claves primarias, filtros, ordenación, selección de filas y edición directa de celdas. Usa líneas divisorias finas, filas compactas y valores NULL en gris.

Incluye un editor SQL con números de línea, resaltado de sintaxis, autocompletado contextual, botón azul “Run Query”, guardado de consultas y pestañas múltiples. El menú de autocompletado debe aparecer como un panel flotante oscuro con esquinas redondeadas y sugerencias de tablas y esquemas.

Incluye también una vista de diagrama del esquema con tablas representadas mediante cajas oscuras, columnas, claves primarias, claves externas y líneas de relación. El diagrama debe utilizar un fondo negro con cuadrícula y permitir hacer zoom y desplazar el lienzo.

Añade una vista Export / Import con selección de tablas, formatos CSV, JSON y SQL, una casilla “Include schema”, botón azul “Export 2 Tables” y una vista previa de los datos en JSON.

Incluye una vista Query History con filtros All, System y User, y una tabla que muestre time, status, table y query. Los estados Success deben ser verdes y los estados Error rojos.

Añade un inspector lateral para revisar todos los campos, relaciones y metadatos de una fila seleccionada. Integra un asistente de IA opcional que pueda generar consultas SQL, explicar tablas, detectar errores y resumir resultados, pero muestra siempre la consulta antes de ejecutarla y exige confirmación para las operaciones que modifiquen datos.

La interfaz debe parecer una aplicación nativa de escritorio para desarrolladores, no un panel web genérico. Debe transmitir velocidad, precisión, control y profesionalidad. Usa el azul eléctrico únicamente para acciones importantes, verde para tablas y estados positivos, rojo para errores y una escala de grises dominante para el resto.
```


### Fuentes:

- DB Pro — características generales, motores compatibles, navegador de datos, editor SQL y explorador de esquema.[^1_1][^1_2]
- DB Pro FAQ — historial, autocompletado, SSH, pestañas, edición y diagramas.[^1_3]
- DB Pro Data Browser — filtros, ordenación, edición directa y grid virtualizado.[^1_5]
- DB Pro Power Features — consultas guardadas, etiquetas, barra de comandos y múltiples pestañas.[^1_4]

<span style="display:none">[^1_10][^1_11][^1_12][^1_13][^1_14][^1_15][^1_16][^1_17][^1_18][^1_19][^1_20][^1_21][^1_22][^1_6][^1_7][^1_8][^1_9]</span>

<div align="center">⁂</div>

[^1_1]: https://www.dbpro.app/

[^1_2]: https://www.dbpro.app/mysql-desktop-client

[^1_3]: https://www.dbpro.app/faq

[^1_4]: https://www.dbpro.app/features/power-features

[^1_5]: https://www.dbpro.app/features/data-browser

[^1_6]: Screenshot_2026-09-23_19-45-04.jpg

[^1_7]: Screenshot_2026-09-23_19-45-04-2.jpg

[^1_8]: Screenshot_2026-09-23_19-45-23-3.jpg

[^1_9]: Screenshot_2026-09-23_19-45-04-4.jpg

[^1_10]: image-5.jpg

[^1_11]: image-6.jpg

[^1_12]: image-7.jpg

[^1_13]: https://www.dbpro.app/blog/introducing-db-pro

[^1_14]: https://x.com/dbproapp

[^1_15]: https://www.dbpro.app/blog/db-pro-is-here

[^1_16]: https://www.dbpro.app/cloud

[^1_17]: https://www.dbpro.app/blog/do-you-even-need-a-database

[^1_18]: https://www.dbpro.app/blog

[^1_19]: https://www.dbpro.app/alternatives/beekeeper-studio

[^1_20]: https://www.dbpro.app/blog/client-database-software

[^1_21]: https://www.dbpro.app/download

[^1_22]: https://www.dbpro.app/studio


---

# pero quiero que describas el color la estetica los colores las lineas la tipografica todo para poder recrear

Sí. Para recrearla bien, no basta con decir “interfaz oscura”: necesitas definir una **paleta por niveles**, una escala de bordes, reglas de contraste, tipografías, tamaños y comportamiento visual. La estética de las capturas se acerca a una aplicación nativa para desarrolladores, con un tema oscuro técnico similar al de un editor de código y una herramienta de administración de bases de datos.

DB Pro utiliza una interfaz de trabajo para consultar, explorar, editar y visualizar bases de datos, pero los valores exactos de color de su aplicación no están publicados oficialmente. Por eso, la siguiente especificación es una reconstrucción visual muy cercana basada en tus capturas, no una afirmación de que sean los valores internos exactos de DB Pro.[^2_1][^2_2]

# 1. Dirección visual

La aplicación debe transmitir estas sensaciones:

- Profesional.
- Técnica.
- Silenciosa.
- Precisa.
- Rápida.
- Sobria.
- Orientada a desarrolladores.
- Similar a un editor de código moderno, pero más refinada.
- Densa en información, sin parecer desordenada.
- Oscura, aunque no completamente negra.

La regla más importante es esta:

> La interfaz no debe parecer una página web con tarjetas colocadas encima de un fondo negro. Debe parecer una aplicación de escritorio nativa, donde todos los elementos forman parte de una misma superficie continua.

La estética combina:

- Dark mode de baja luminosidad.
- Líneas divisorias muy sutiles.
- Superficies superpuestas mediante pequeñas diferencias de gris.
- Azul eléctrico como color de acción.
- Verde para tablas, conexiones y estados positivos.
- Tipografía pequeña y perfectamente alineada.
- Mucho control horizontal.
- Muy pocas sombras.
- Muy pocos degradados visibles.
- Nada de colores saturados ocupando grandes áreas.

En interfaces oscuras profesionales es preferible utilizar varios tonos de gris en lugar de un negro absoluto, porque las superficies ligeramente más claras permiten distinguir profundidad, paneles y elevación.[^2_3]

# 2. Paleta de colores

## Fondo principal

El fondo general debe ser un negro azulado muy oscuro, no negro puro.

```css
--background: #101114;
```

Alternativas cercanas:

```text
#0F1013
#111216
#121316
```

Este color se utiliza en:

- Pantalla inicial.
- Fondo general del espacio de trabajo.
- Zonas vacías.
- Fondo del lienzo de diagramas.
- Área principal del editor SQL.

Debe parecer casi negro a primera vista, pero conservar suficiente diferencia respecto a otros componentes.

No utilices `#000000` como fondo principal. El negro absoluto hace que las tarjetas, líneas y paneles pierdan profundidad.

## Fondo de la barra superior

La barra superior debe ser ligeramente más oscura o prácticamente igual que el fondo principal.

```css
--topbar-background: #0D0E10;
```

Alternativas:

```text
#0E0F11
#111214
#121316
```

La barra no debe destacar como una franja independiente muy marcada. Debe integrarse en la ventana mediante una línea inferior.

## Panel lateral

La barra lateral izquierda debe tener un gris apenas más claro que el fondo general.

```css
--sidebar-background: #151619;
```

Alternativas:

```text
#141519
#16171A
#17181C
```

La diferencia con el fondo principal debe ser pequeña, aproximadamente entre 3 y 6 puntos por canal RGB. Si la haces demasiado clara, parecerá un panel administrativo convencional.

## Superficie de tarjetas

Las tarjetas de conexiones y elementos recientes utilizan una superficie de gris oscuro.

```css
--card-background: #1D1E22;
```

Alternativas:

```text
#1B1C20
#1E1F23
#202126
```

El objetivo es que se vean claramente, pero sin parecer botones gigantes.

## Superficie elevada

Los menús desplegables, paneles flotantes, sugerencias de autocompletado e inspectores deben ser algo más claros:

```css
--elevated-background: #202125;
```

Alternativas:

```text
#222328
#24252A
#1F2024
```

Utiliza esta superficie para elementos que flotan sobre otra superficie:

- Menús.
- Autocompletado SQL.
- Menús contextuales.
- Paneles de inspección.
- Selectores de conexión.
- Diálogos modales.


## Superficie seleccionada

Una fila seleccionada o una pestaña activa debe utilizar un gris ligeramente más claro, no necesariamente azul.

```css
--selected-background: #292A30;
```

Alternativas:

```text
#27282D
#2B2C32
#25262B
```

El azul se reserva para acciones importantes. La selección normal debe ser neutral para que la interfaz no se llene de azul.

## Bordes

Los bordes son muy importantes, pero deben ser discretos.

```css
--border: #2A2C31;
```

Alternativas:

```text
#292B30
#303238
#34363C
```

Para bordes todavía más sutiles:

```css
--border-subtle: #222429;
```

Los bordes deben tener una opacidad visual baja. Si tu tecnología soporta transparencia:

```css
border-color: rgba(255, 255, 255, 0.10);
```

Para separadores internos:

```css
border-color: rgba(255, 255, 255, 0.07);
```

No uses bordes blancos ni negros puros.

# 3. Colores de texto

## Texto principal

El texto principal no debe ser blanco puro. Utiliza un blanco ligeramente grisáceo.

```css
--text-primary: #E8E9EC;
```

Alternativas:

```text
#E5E7EB
#ECEDEF
#F1F2F4
```

Este color se utiliza para:

- Nombres de conexiones.
- Títulos.
- Nombres de tablas.
- Encabezados de columnas.
- Consultas SQL importantes.
- Acciones principales.

El blanco puro `#FFFFFF` produce demasiado brillo en una interfaz con muchos textos pequeños.

## Texto secundario

```css
--text-secondary: #A4A7AE;
```

Alternativas:

```text
#9EA1A8
#A7AAB1
#B0B2B8
```

Se utiliza para:

- Tipo de motor de base de datos.
- Host.
- Descripciones.
- Subtítulos.
- Texto de botones secundarios.
- Nombres de columnas no seleccionadas.


## Texto terciario

```css
--text-muted: #73767F;
```

Alternativas:

```text
#6E7179
#777A82
#80838A
```

Se utiliza para:

- Atajos de teclado.
- Placeholders.
- Fechas.
- Metadatos.
- Etiquetas secundarias.
- Elementos desactivados.

El texto terciario no debe utilizarse para información esencial.

## Texto desactivado

```css
--text-disabled: #4E5158;
```

Debe utilizarse únicamente en controles inactivos o no disponibles.

# 4. Colores de acción

## Azul principal

El azul eléctrico es el color de acción de la aplicación.

```css
--accent-blue: #2868F6;
```

Alternativas cercanas:

```text
#2563EB
#2F6DF6
#3478F6
```

Se usa para:

- Botón `New`.
- Botón `Insert`.
- Botón `Run Query`.
- Botón `Export`.
- Indicadores de selección importante.
- Enlaces activos.
- Foco del teclado.
- Elementos interactivos principales.

El azul debe aparecer en áreas pequeñas. No utilices un fondo azul para toda la barra superior o toda la pantalla.

## Azul al pasar el cursor

```css
--accent-blue-hover: #3978FF;
```

El estado hover puede ser un 8–15% más luminoso que el estado normal.

## Azul presionado

```css
--accent-blue-pressed: #1E55D1;
```

El botón debe oscurecerse ligeramente al pulsarlo, no cambiar a otro color.

## Verde de tablas

Los iconos de tablas utilizan un verde brillante pero controlado:

```css
--table-green: #25C98A;
```

Alternativas:

```text
#22C985
#24C78A
#2ACD8C
```

Se usa para:

- Iconos de tablas.
- Indicadores de conexión activa.
- Elementos relacionados con datos.
- Estado positivo.
- Puntos o pequeños marcadores.

No uses este verde como color de fondo grande.

## Verde de éxito

```css
--success: #19B86B;
```

Para etiquetas como:

```text
Success
Connected
Saved
```

La etiqueta puede tener:

```css
background: rgba(25, 184, 107, 0.14);
color: #34D88A;
border: 1px solid rgba(25, 184, 107, 0.35);
```


## Rojo de error

```css
--error: #E34B52;
```

Para:

```text
Error
Failed
Disconnected
```

Usa un fondo rojo translúcido, no un bloque rojo sólido:

```css
background: rgba(227, 75, 82, 0.14);
color: #FF6B72;
border: 1px solid rgba(227, 75, 82, 0.35);
```


## Amarillo de advertencia

```css
--warning: #D9A441;
```

Utilízalo para:

- Cambios no guardados.
- Operaciones potencialmente destructivas.
- Advertencias de conexión.
- Consultas que modifican datos.


# 5. Cuadrícula del fondo

La pantalla inicial tiene un fondo decorativo con una cuadrícula extremadamente sutil.

La cuadrícula está formada por:

- Líneas verticales.
- Líneas horizontales.
- Separación aproximada de 38 a 48 píxeles.
- Color gris casi imperceptible.
- Opacidad muy baja.
- Sin perspectiva.
- Sin animación.
- Sin brillo.

Un ejemplo CSS:

```css
.home-background {
  background-color: #101114;
  background-image:
    linear-gradient(
      rgba(255, 255, 255, 0.035) 1px,
      transparent 1px
    ),
    linear-gradient(
      90deg,
      rgba(255, 255, 255, 0.035) 1px,
      transparent 1px
    );
  background-size: 48px 48px;
}
```

Para hacerla todavía más sutil:

```css
background-image:
  linear-gradient(rgba(255, 255, 255, 0.025) 1px, transparent 1px),
  linear-gradient(90deg, rgba(255, 255, 255, 0.025) 1px, transparent 1px);
```

La cuadrícula no debe competir con el contenido. Al mirar la aplicación, el usuario debe percibir primero el logo y las tarjetas, y solo después notar las líneas.

En la vista de tablas, la cuadrícula decorativa puede desaparecer. Allí debe predominar una cuadrícula funcional formada por las líneas de las filas y columnas.

# 6. Líneas y divisores

Las líneas de la interfaz deben ser rectas, finas y discretas.

## Grosor

Usa normalmente:

```css
border-width: 1px;
```

No utilices bordes de 2 o 3 píxeles salvo en:

- Estado de foco.
- Indicador de selección importante.
- Resaltado de una pestaña activa.


## Color de divisores

```css
--divider: rgba(255, 255, 255, 0.075);
```

En CSS:

```css
border-color: rgba(255, 255, 255, 0.08);
```


## Líneas de tablas

Las líneas de la tabla deben ser un poco más visibles que las líneas decorativas:

```css
--table-grid: #282A2F;
```

La tabla debe sentirse estructurada, pero no como una hoja de cálculo blanca.

## Línea de foco

Cuando un campo está enfocado:

```css
outline: 1px solid #2868F6;
box-shadow: 0 0 0 2px rgba(40, 104, 246, 0.16);
```

El foco debe ser visible, pero no emitir un resplandor exagerado.

# 7. Bordes redondeados

La interfaz utiliza esquinas redondeadas, aunque no excesivamente redondeadas.

## Ventana o panel grande

```css
border-radius: 10px;
```


## Tarjetas

```css
border-radius: 9px;
```


## Botones

```css
border-radius: 7px;
```


## Campo de búsqueda

```css
border-radius: 9px;
```


## Etiquetas de estado

```css
border-radius: 5px;
```


## Indicadores pequeños

```css
border-radius: 999px;
```

No utilices `border-radius: 24px` en todos los componentes. Eso haría que la aplicación pareciera una interfaz móvil o una página de marketing.

# 8. Sombras y profundidad

La aplicación apenas utiliza sombras visibles.

En lugar de grandes sombras, la profundidad se comunica con:

1. Diferencias de color entre superficies.
2. Bordes finos.
3. Posición de los paneles.
4. Pequeños cambios de luminosidad.
5. Separación entre componentes.

Para menús flotantes puedes usar:

```css
box-shadow:
  0 10px 30px rgba(0, 0, 0, 0.35),
  0 2px 8px rgba(0, 0, 0, 0.25);
```

Para tarjetas normales:

```css
box-shadow: none;
```

O una sombra mínima:

```css
box-shadow: 0 2px 8px rgba(0, 0, 0, 0.12);
```

No uses sombras azules alrededor de todos los botones. El azul debe aparecer por el color del botón, no mediante un glow.

# 9. Tipografía

## Fuente principal

La opción más cercana para una aplicación de escritorio moderna sería:

```text
Inter
```

Alternativas:

```text
Geist
SF Pro Display
Segoe UI
IBM Plex Sans
```

Orden recomendado para una aplicación multiplataforma:

```css
font-family:
  Inter,
  ui-sans-serif,
  system-ui,
  -apple-system,
  BlinkMacSystemFont,
  "Segoe UI",
  sans-serif;
```

La tipografía debe tener una apariencia:

- Neutral.
- Compacta.
- Muy legible.
- Sin rasgos decorativos.
- Con formas geométricas suaves.
- Bien espaciada.
- Parecida a una herramienta de desarrollo.


## Fuente para SQL y datos

Para el editor SQL y algunos valores de las tablas:

```text
JetBrains Mono
```

Alternativas:

```text
IBM Plex Mono
SF Mono
Cascadia Code
Fira Code
```

CSS:

```css
font-family:
  "JetBrains Mono",
  "SFMono-Regular",
  Consolas,
  "Liberation Mono",
  monospace;
```

La fuente monoespaciada no debe utilizarse para toda la interfaz. Úsala en:

- Consultas SQL.
- Valores tabulares.
- Identificadores técnicos.
- Rutas de archivos.
- Hosts.
- Nombres de columnas, si buscas una apariencia más técnica.


## Tamaños recomendados

### Menú superior

```text
12 px
Peso 400
Color #A4A7AE
```


### Títulos de sección

```text
14 px
Peso 600
Color #E8E9EC
```

Ejemplos:

```text
Recents
Saved Connections
Tables
```


### Nombre de conexión

```text
13 px
Peso 500
Color #E8E9EC
```


### Metadatos de conexión

```text
11 px
Peso 400
Color #73767F
```

Ejemplo:

```text
sqlite • localhost
```


### Texto de botones

```text
13 px
Peso 500
```


### Placeholder

```text
13 px
Peso 400
Color #73767F
```


### Texto de tabla

```text
12 px o 13 px
Peso 400
```


### Encabezado de tabla

```text
12 px
Peso 500
Color #B9BBC1
```


### Consulta SQL

```text
13 px o 14 px
Line-height: 1.6
```


## Pesos

Usa pocos pesos:

```text
400 — texto normal
500 — botones y nombres importantes
600 — títulos y secciones
700 — solo para elementos muy destacados
```

No uses texto en negrita para cada componente. La interfaz de DB Pro obtiene su elegancia del contraste de superficies y del espaciado, no de una tipografía pesada.

# 10. Espaciado

El espaciado debe seguir una escala consistente basada en múltiplos de 4.

```text
4 px   — separación mínima
8 px   — separación entre icono y texto
12 px  — padding de controles pequeños
16 px  — padding estándar
20 px  — separación entre secciones
24 px  — separación de grupos grandes
32 px  — separación principal
```


## Tarjetas

Una tarjeta de conexión puede utilizar:

```css
padding: 12px 14px;
```

Estructura:

```text
[icono]  Nombre de conexión
         motor • host
```

El espacio entre el icono y el texto debe ser de aproximadamente 10 píxeles.

## Buscador

```css
height: 36px;
padding: 0 12px;
```

El icono debe estar separado del texto por 9 o 10 píxeles.

## Botones

```css
height: 34px;
padding: 0 12px;
```

El botón azul principal puede ser ligeramente más alto:

```css
height: 36px;
padding: 0 14px;
```


# 11. Iconos

Los iconos deben ser lineales y pequeños.

Características:

- Grosor de línea aproximado de 1.5 píxeles.
- Tamaño normal de 14 a 16 píxeles.
- Color gris claro o gris medio.
- Sin iconos tridimensionales.
- Sin exceso de detalle.
- Alineación central perfecta.

Usa iconos simples para:

- Buscar.
- Configuración.
- Actualizar.
- Añadir.
- Filtrar.
- Exportar.
- Historial.
- Diagrama.
- Base de datos.
- Tabla.
- Carpeta.
- Cerrar.
- Expandir.
- Ejecutar.

Los iconos de motores de bases de datos sí pueden tener colores específicos, porque sirven para reconocer visualmente el tipo de conexión.

# 12. Botones

## Botón azul principal

Debe ser compacto, sólido y claramente accionable.

```css
.primary-button {
  background: #2868F6;
  color: #FFFFFF;
  border: 1px solid #2868F6;
  border-radius: 7px;
  height: 34px;
  padding: 0 13px;
  font-size: 13px;
  font-weight: 500;
}
```

Hover:

```css
.primary-button:hover {
  background: #3978FF;
}
```

No añadas un degradado fuerte. El botón debe ser azul uniforme.

## Botón secundario

```css
.secondary-button {
  background: #1D1E22;
  color: #A4A7AE;
  border: 1px solid #2A2C31;
  border-radius: 7px;
}
```

Hover:

```css
background: #25262B;
color: #E8E9EC;
```


## Botón de texto

Los botones pequeños, como `Refresh` o `Filter`, pueden carecer de fondo visible:

```css
background: transparent;
color: #A4A7AE;
border: 1px solid transparent;
```

Al pasar el cursor:

```css
background: #1D1E22;
color: #E8E9EC;
border-color: #2A2C31;
```


# 13. Pestañas

Las pestañas deben ser compactas y rectangulares.

Pestaña inactiva:

```css
background: transparent;
color: #73767F;
```

Pestaña activa:

```css
background: #1D1E22;
color: #E8E9EC;
```

El indicador activo puede ser:

- Un fondo ligeramente más claro.
- Una línea azul de 2 píxeles en la parte inferior.
- Un borde superior muy discreto.

No uses pestañas grandes con colores intensos. Deben parecer documentos abiertos dentro de un espacio de trabajo.

# 14. Tarjetas de conexiones

Cada tarjeta debe ser horizontal y de tamaño medio.

Configuración aproximada:

```css
.connection-card {
  width: 280px;
  height: 48px;
  padding: 9px 12px;
  background: #1D1E22;
  border: 1px solid #2A2C31;
  border-radius: 9px;
}
```

En la captura, las tarjetas no tienen una sombra fuerte ni un icono gigante. El icono ocupa aproximadamente 28 o 30 píxeles.

La estructura visual es:

```text
┌──────────────────────────────────────────────┐
│ [icono]  Demo Database                        │
│          sqlite • localhost                   │
└──────────────────────────────────────────────┘
```

El nombre debe aparecer en la primera línea. El tipo y el host deben aparecer en la segunda con menor contraste.

# 15. Tabla de datos

La tabla es más plana que las tarjetas.

## Cabecera

```css
background: #18191D;
border-bottom: 1px solid #303238;
```


## Filas

```css
background: #101114;
border-bottom: 1px solid #24262B;
```


## Fila hover

```css
background: #17191D;
```


## Fila seleccionada

```css
background: rgba(40, 104, 246, 0.12);
```

La selección no debe convertir toda la fila en azul brillante. Debe ser un azul oscuro translúcido.

## Encabezados

Los encabezados deben ser compactos y ligeramente más claros que las filas:

```text
id
name
description
parent_id
```

Añade iconos de tipo de dato pequeños antes del nombre:

- Llave para clave primaria.
- `A` para texto.
- `123` para números.
- Calendario para fechas.
- Icono booleano para valores verdadero/falso.


# 16. Editor SQL

El editor debe parecer un editor de código integrado.

```css
.sql-editor {
  background: #101114;
  color: #E8E9EC;
  font-family: "JetBrains Mono", monospace;
  font-size: 13px;
  line-height: 1.6;
}
```

Colores recomendados para sintaxis:

```text
Palabras reservadas: #4F9BFF
Nombres de tablas: #70D6A0
Nombres de columnas: #E2C078
Strings: #D98B8B
Números: #B9A0E8
Comentarios: #656A73
```

Ejemplo:

```sql
SELECT *
FROM orders
WHERE status = 'completed';
```

Visualmente:

- `SELECT`, `FROM` y `WHERE` en azul.
- `orders` en verde azulado.
- `'completed'` en rojo rosado suave.
- El texto normal en gris claro.
- Los números de línea en gris apagado.
- El cursor en blanco o azul.
- El autocompletado en un panel gris elevado.


# 17. Panel de autocompletado

El menú de sugerencias debe ser una caja flotante oscura.

```css
.autocomplete {
  background: #202125;
  border: 1px solid #34363C;
  border-radius: 9px;
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.42);
}
```

Cada sugerencia debe tener:

- Icono de tabla o esquema.
- Texto principal en gris claro.
- Texto secundario opcional.
- Altura de 30 a 34 píxeles.
- Padding horizontal de 10 o 12 píxeles.

La opción seleccionada debe usar:

```css
background: #2A2C33;
color: #FFFFFF;
```


# 18. Ventanas y diálogos

Los diálogos deben tener una superficie más clara que el fondo, pero nunca blanca.

```css
.modal {
  background: #1D1E22;
  border: 1px solid #34363C;
  border-radius: 12px;
  box-shadow: 0 18px 50px rgba(0, 0, 0, 0.5);
}
```

El fondo detrás del diálogo debe oscurecerse ligeramente:

```css
backdrop-filter: blur(3px);
background: rgba(0, 0, 0, 0.35);
```

Los diálogos de acciones destructivas deben utilizar rojo solamente en:

- El icono de advertencia.
- El botón destructivo.
- El texto de advertencia.

No conviertas todo el diálogo en rojo.

# 19. Estado conectado y desconectado

La aplicación debe comunicar estados mediante pequeños indicadores.

## Conectado

```text
Punto verde pequeño
Texto: Connected
Color: #25C98A
```


## Desconectado

```text
Punto rojo pequeño
Texto: Disconnected
Color: #E34B52
```


## Cambios sin guardar

```text
Punto amarillo pequeño
Color: #D9A441
```

El punto debe medir aproximadamente entre 6 y 7 píxeles.

# 20. Prompt completo para tu modelo

Puedes proporcionar este texto directamente al modelo que vaya a generar la aplicación:

```text
Recreate a native desktop database management application with a visual language inspired by modern developer tools such as DB Pro, but do not copy branding, logos, or proprietary assets.

Use a refined dark theme based on layered charcoal surfaces rather than pure black. The global background should be #101114 or a very similar dark blue-gray. The top application bar should use #0D0E10. The left sidebar should use #151619. Cards and standard panels should use #1D1E22. Elevated menus, autocomplete popovers, inspectors, and modal dialogs should use #202125 or #222328.

The interface must have subtle one-pixel borders, usually #2A2C31 or rgba(255,255,255,0.08). Internal separators should be even more subtle, around rgba(255,255,255,0.06). Avoid thick borders, strong shadows, excessive gradients, and pure white backgrounds. Use very soft shadows only for floating elements.

The overall visual style is quiet, technical, premium, and native to a desktop operating system. It should resemble a high-quality SQL editor combined with a database explorer. The application must feel precise and dense, but never visually crowded.

Use Inter, Geist, SF Pro, or Segoe UI as the primary font. Use JetBrains Mono, IBM Plex Mono, or SF Mono for SQL code and technical values. Use regular weight 400 for normal text, medium weight 500 for buttons and important labels, and semibold weight 600 for section titles. Avoid excessive bold text.

Primary text should be #E8E9EC. Secondary text should be #A4A7AE. Muted text and placeholders should be #73767F. Disabled text should be around #4E5158. Never use pure white for all text because it creates glare on a dark interface.

Use #2868F6 as the main action blue for buttons such as New, Insert, Run Query, and Export. Use #3978FF for hover and #1E55D1 for pressed states. Use #25C98A for table icons, connected indicators, and successful states. Use #E34B52 for errors, #D9A441 for warnings, and translucent tinted backgrounds for status badges.

The initial home screen should have a nearly black background with a very subtle square grid. Use horizontal and vertical one-pixel lines with rgba(255,255,255,0.025) to rgba(255,255,255,0.035), spaced approximately 48 pixels apart. The grid must remain decorative and almost invisible.

Use rounded corners consistently but moderately: 7 pixels for buttons, 9 pixels for cards and search fields, 10 to 12 pixels for large panels and dialogs, and 5 pixels for status badges. Avoid excessive pill-shaped components except for compact status indicators.

The application should have a compact top menu with File, Edit, View, and Help. The home screen should center a dark rounded-square application logo, a small version label, and a wide command search field with a magnifying glass icon and the placeholder “Search connections, pins, and recents...”. The search field should be approximately 36 pixels high, with a #1D1E22 background, one-pixel border, nine-pixel radius, and a small muted keyboard shortcut such as Ctrl K on the right.

Below the search field, add a “Recents” section with compact horizontal cards for recently opened queries, connections, and tables. Cards should use #1D1E22, one-pixel #2A2C31 borders, nine-pixel radius, and approximately 12 pixels of internal padding.

Add a “Saved Connections” section with a secondary dark “Import / Export” button and a blue primary “New +” button. Show connection cards in a horizontal grid. Each card should contain a small colored database icon, a primary connection name in #E8E9EC, and a secondary engine-and-host line in #73767F. Keep the cards compact and horizontal rather than large dashboard tiles.

When a connection is opened, show a left sidebar in #151619 with the connection name, a Tables section, refresh/add/search icons, and a compact list of tables. Use small line icons, 14–16 pixels, with a stroke width of approximately 1.5 pixels. The selected table should use a slightly lighter neutral background rather than a bright blue background.

The main workspace should use tabs for tables, SQL queries, and schema diagrams. Active tabs should use #1D1E22 and #E8E9EC. Inactive tabs should be transparent and use #73767F. Optionally add a subtle two-pixel blue active indicator.

The table browser should use a flat dark surface with a compact toolbar containing Insert, Refresh, Filter, sorting controls, and Export. The data grid should have a #18191D header, #101114 rows, one-pixel horizontal dividers around #24262B, and hover rows around #17191D. Use small technical typography, compact row heights, adjustable columns, inline editing, sorting, filtering, and row selection. Use tinted blue selection backgrounds rather than solid blue rows.

The SQL editor should resemble a modern code editor, with #101114 as the background, line numbers in #656A73, SQL keywords in #4F9BFF, table names in #70D6A0, strings in #D98B8B, numbers in #B9A0E8, and comments in #656A73. Include a blue Run Query button and a dark floating autocomplete panel with rounded corners and a subtle shadow.

The schema diagram should use a dark canvas with a faint grid, dark gray table boxes, lighter headers, small readable column names, primary-key icons, foreign-key icons, and thin gray or blue relationship lines. Use zoom and pan interactions.

The export view should include a dark panel with CSV, JSON, and SQL format options, an Include schema checkbox, a blue Export button, a table-selection area, and a JSON preview using monospaced typography and syntax highlighting.

The query history view should use a compact dark table with columns such as time, status, table, and query. Display Success with a green translucent badge and Error with a red translucent badge. Keep status colors localized to badges rather than filling entire rows.

The final result must look like a focused native desktop application for developers. It should not look like a generic web dashboard, a colorful SaaS landing page, or a mobile interface. Prioritize alignment, restraint, subtle contrast, compact controls, consistent spacing, and high-quality dark-mode typography.
```


# 21. Resumen práctico de variables CSS

Puedes comenzar tu implementación con estas variables:

```css
:root {
  --bg: #101114;
  --bg-topbar: #0D0E10;
  --bg-sidebar: #151619;
  --surface: #1D1E22;
  --surface-elevated: #202125;
  --surface-hover: #25262B;
  --surface-selected: #292A30;

  --border: #2A2C31;
  --border-strong: #34363C;
  --divider: rgba(255, 255, 255, 0.075);

  --text-primary: #E8E9EC;
  --text-secondary: #A4A7AE;
  --text-muted: #73767F;
  --text-disabled: #4E5158;

  --accent: #2868F6;
  --accent-hover: #3978FF;
  --accent-pressed: #1E55D1;

  --green: #25C98A;
  --success: #19B86B;
  --error: #E34B52;
  --warning: #D9A441;

  --radius-sm: 5px;
  --radius-md: 7px;
  --radius-card: 9px;
  --radius-lg: 12px;

  --font-ui:
    Inter,
    ui-sans-serif,
    system-ui,
    -apple-system,
    BlinkMacSystemFont,
    "Segoe UI",
    sans-serif;

  --font-code:
    "JetBrains Mono",
    "SFMono-Regular",
    Consolas,
    monospace;
}
```

La clave para aproximarte a la estética no es elegir un único color negro, sino mantener una jerarquía muy controlada: fondo oscuro, paneles apenas más claros, bordes casi invisibles, texto gris claro, azul reservado para acciones, verde para datos y tipografía pequeña pero extremadamente limpia.

<span style="display:none">[^2_10][^2_11][^2_4][^2_5][^2_6][^2_7][^2_8][^2_9]</span>

<div align="center">⁂</div>

[^2_1]: https://www.dbpro.app/

[^2_2]: https://www.dbpro.app/faq

[^2_3]: https://m2.material.io/design/color/dark-theme.html

[^2_4]: https://tubikstudio.com/blog/ui-inspiration-14-elegant-interfaces-using-dark-background/

[^2_5]: https://kotaku.com/games/trainz-railroad-simulator-2019-pro-train-db-slash-dr-auxiliary-train/gallery/6

[^2_6]: https://www.dbpro.app/blog/a-new-look-for-db-pro

[^2_7]: https://www.dbpro.app/sqlite-desktop-client

[^2_8]: https://nicelydone.club/tags/dark-ui

[^2_9]: https://screencraftapp.com/blog/dark-mode-app-screenshots-conversion-guide

[^2_10]: https://es.pinterest.com/pin/992269730415453092/

[^2_11]: https://appscreenmagic.com/guides/app-screenshot-design-tips

