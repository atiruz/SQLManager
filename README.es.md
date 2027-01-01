# SQLManager

[English](README.md) · **Español**

Gestor de PostgreSQL de escritorio escrito en Rust.

## Descargar la versión 1.1 (rev. 261231)

| Sistema | Descarga directa | Instalación |
|---|---|---|
| macOS (Apple Silicon) | [SQLManager-1.1-macos-arm64.dmg](https://github.com/atiruz/SQLManager/releases/download/v1.1/SQLManager-1.1-macos-arm64.dmg) | Abrir y arrastrar a Aplicaciones |
| Windows (64 bits) | [SQLManager-1.1-windows-x64.exe](https://github.com/atiruz/SQLManager/releases/download/v1.1/SQLManager-1.1-windows-x64.exe) | No se instala: se abre directamente |
| Linux (x86_64) | [SQLManager-1.1-linux-x86_64](https://github.com/atiruz/SQLManager/releases/download/v1.1/SQLManager-1.1-linux-x86_64) | `chmod +x SQLManager-1.1-linux-x86_64` y ejecutar |

[Todas las versiones](https://github.com/atiruz/SQLManager/releases)

- Los programas no están firmados por Apple ni por Microsoft. En macOS, la primera
  vez: Ajustes del Sistema → Privacidad y seguridad → «Abrir igualmente».
- En Linux hace falta glibc 2.36 o posterior (Debian 12, Ubuntu 23.04, Fedora 37),
  OpenSSL 3, libdbus y GNOME Keyring o KWallet.
- Los respaldos usan `pg_dump` y `pg_restore`; los túneles SSH, `ssh`.

## Capturas

| Pantalla de inicio | Resultados de una consulta |
|---|---|
| ![Pantalla de inicio](img/01-welcome.jpg) | ![Resultados de una consulta](img/02-query-results.jpg) |

| Campos de una tabla | Diagrama de la base |
|---|---|
| ![Campos de una tabla](img/03-table.jpg) | ![Diagrama de la base](img/04-diagram.jpg) |

Tomadas en macOS con datos de ejemplo (interfaz en inglés). Para añadir otras, guárdelas en [img/](img/) y enlácelas aquí.

## Compilar

```bash
cargo run
```

## Interfaces

El proyecto es un workspace de Cargo: la lógica está en `app-core` y hay tres interfaces.

| Carpeta | Para | Cómo se compila |
|---|---|---|
| `app-egui` | Windows y Linux (egui) | `cargo run` o `./instalar.sh` |
| `app-macos` | macOS, SwiftUI (UniFFI) | `./build-macos.sh` |
| `app-desktop` | prueba con Iced, no se distribuye | `cargo run -p app-desktop` |

`app-macos` (SwiftUI) sigue la distribución de egui; el detalle está en
[FUNCIONES.md](FUNCIONES.md). `app-desktop` (Iced) cubre el uso diario, sin esa distribución.

## Funciones

- ⌘K busca acciones, bases registradas y objetos de la base activa. Las mismas acciones están en los menús
  de la barra de macOS.
- Clic derecho en un servidor o base → «Color», para distinguirlos (en el árbol, la barra de ventanas y una
  franja bajo la barra superior).
- Cada conexión se llama «base en servidor»; cambiar el nombre del servidor actualiza las suyas.
- En la consulta, Ctrl+Espacio lista tablas, vistas, funciones, secuencias y tipos; donde va una columna
  (`WHERE`, `ON`, `SELECT`, `ORDER BY`…) lista las de las tablas de la consulta, con su alias si son varias.
  Se filtra al escribir y se elige con flechas, Intro, Tab o el ratón. Tras `alias.` ofrece sus columnas.
- Tema claro, oscuro o el del sistema.
- Conexiones guardadas (SQLite local); contraseñas en el llavero del sistema.
- Edición del registro (conexión, opciones, SSL, túnel) con prueba de conexión y nombre del servidor.
- Botones Conectar y Desconectar para la base seleccionada, y administrador de registros por
  servidor: registrar o quitar bases, detectar las que ya no existen, editar o quitar el servidor.
- Menú «Base de datos» con registro, conexión, crear y eliminar bases y plantillas de objetos.
- Rejilla: orden por columna, filtro, agrupación por varias columnas, conteo/suma/promedio/mínimo/
  máximo por grupo y total, columnas ocultables y visor de celdas (texto, JSON, hexadecimal, imagen).
- Editar datos de tablas (con vista previa del SQL), diseñador de tablas, usuarios y permisos,
  actividad y bloqueos, y mantenimiento (ANALYZE, VACUUM, REINDEX).
- Cada objeto se abre en su pestaña: campos (clave primaria, foráneas, únicas, no nulo, valor
  por defecto y descripción), claves foráneas, restricciones, índices, disparadores y DDL.
- Abajo, la lista de ventanas: consultas de cada base y objetos abiertos. La × de cada objeto (o el botón central del ratón) cierra su ventana. Las consultas van en
  pestañas numeradas: ⌘/Ctrl+N crea una; clic derecho (o doble clic) permite renombrar y borrar.
- Debajo de las pestañas de consulta se ven filas, avisos (NOTICE) y errores de cada ejecución.
- Solo se muestran resultados con filas. «Conservar resultados» suma los de cada ejecución (hasta 20).
- Plantillas de teclado (botón «Plantillas…»): p. ej. `s*` y espacio escribe `SELECT * FROM `.
- Los resultados van por defecto en una pestaña aparte.
- Al desconectar se cierran las ventanas de esa conexión; al volver a conectar se abren de nuevo.
- El DDL de vistas, tablas y tipos se muestra con el mismo formato que las consultas; las funciones, tal como están.
- «Configuración» exporta e importa conexiones, pestañas de consulta, fichas abiertas, plantillas, favoritos y preferencias en un JSON sin
  contraseñas. Importar nunca reemplaza: si ya hay una conexión al mismo servidor y base, recibe las consultas
  y fichas del archivo. «Importar» también lee el `.reg` de la aplicación anterior; las contraseñas se escriben una
  vez por servidor («Contraseñas por servidor»). Para convertir un archivo sin abrir la aplicación:
  `cargo run --example convertir -- origen.reg destino.json`.
- «Usuarios» (o clic derecho en el servidor) abre como ventana interna, igual que cada usuario o grupo que se
  edite, y administra los roles de un servidor: usuarios y grupos con sus
  atributos, pertenencia y `CONNECT` a cada base. No modifica `pg_hba.conf` (desde qué equipos se admite cada uno).
- Las secuencias abren en «Secuencia»: siguiente valor, inicial, incremento, límites, caché, ciclo, dueño,
  descripción, esquema y nombre. «Compilar» muestra el SQL y lo ejecuta en una transacción al confirmar.
- En el DDL los tipos van en mayúsculas y `character varying` se escribe `VARCHAR`. Las funciones salen con un
  argumento por línea, `$body$`, `LANGUAGE` al final y el cuerpo PL/pgSQL sangrado por bloques. El formato solo
  cambia espacios y mayúsculas del cuerpo; si algo más difiriera, el cuerpo se muestra como está.
- Las funciones y procedimientos abren en «Código»: se editan y «Compilar» (F9 o ⌘/Ctrl+F9) las prueba en una
  transacción que se revierte; solo «Confirmar y guardar» las cambia. PL/pgSQL comprueba la sintaxis, no que
  las tablas y columnas usadas dentro existan.
- El DDL y el editor colorean palabras reservadas, tipos, funciones, operadores, cadenas, números,
  comentarios y objetos de la base, también dentro del cuerpo de las funciones.
- En los resultados, los números van a la derecha, los booleanos como casilla (marcada, vacía o raya si es NULL)
  y cada columna se ajusta a su contenido. Doble clic edita la celda; la fila se guarda con «Confirmar»
  (⌘/Ctrl+S) o se descarta con «Cancelar». Con una celda marcada, las flechas pasan a las vecinas e Intro (o doble clic) la edita; «NULL» vacía solo esa celda. Se puede añadir, eliminar y recargar filas. Requiere que el
  resultado salga de una sola tabla e incluya su clave primaria.
- «Ver celda» reconoce JSON y XML; el XML se muestra con sangría y colores, y «Texto» lo deja tal como está guardado.
  En la pestaña XML se puede comprobar que esté bien formado y validarlo contra un esquema XSD que se elija; los errores
  indican línea y columna. Lo que el esquema pide con `include`/`import` se reúne solo (también si está en ISO-8859-1,
  en otra carpeta o figura como dirección de internet y hay un archivo con ese nombre); nunca se descarga nada. Si el XML
  no declara espacio de nombres y el esquema sí lo tiene, se valida con el del esquema y se avisa.
- En el árbol, un clic marca el objeto y el doble clic lo abre.
- Cada objeto del árbol lleva su icono (las funciones distinguen valor, conjunto `SETOF`/`TABLE` y procedimiento).
  Los nombres se recortan al ancho del panel y el completo aparece al pasar el cursor.
- «Buscar base u objeto» salta a la coincidencia mientras se escribe; Enter y Shift+Enter recorren las demás.
- Los grupos salen cerrados salvo el de la fila seleccionada; el encabezado «Grupo» invierte su orden.
- F9 ejecuta la consulta; con texto seleccionado, solo eso. ⌘/Ctrl+D deja los resultados debajo o en una pestaña.
- En la rejilla se agrupa arrastrando encabezados; la ficha de tablas y vistas tiene sección Datos.
- El editor numera las líneas y, al escribir `alias.` o `tabla.`, sugiere las columnas.
- En el editor, los objetos de la base van subrayados: ⌘+clic o Ctrl+clic los abre.
- Excel: exportar (.xlsx) la vista o la consulta completa, e importar desde .xlsx/.xls/.ods o CSV.
- Cada pestaña usa su propia sesión de base de datos. Al reabrir se recuperan las pestañas
  y su SQL.
- Opciones por conexión: límite al consultar tablas, filas máximas en la rejilla y modo
  transacción con Confirmar/Revertir (la carga CSV usa su propia conexión y no entra en ella).
- Túnel SSH con el cliente OpenSSH del sistema: clave, frase, contraseña o agente.
- Túnel por un proxy HTTP (método `CONNECT`), con o sin usuario y contraseña. El proxy debe permitir llegar al
  puerto de PostgreSQL; las credenciales del proxy viajan sin cifrar, así que conviene activar SSL.
- Diagrama de la base (clic derecho en un esquema, menú «Herramientas» o ⌘/Ctrl+K): tablas, columnas, claves y
  relaciones colocadas automáticamente, con zoom. Doble clic en una tabla la abre.
- SSL: disable, prefer, require, verify-full.
- Asistente para registrar una base, varias o todas las de un servidor, con objetos del
  sistema opcionales.
- Sin ninguna conexión abierta se muestra una pantalla de bienvenida (las 10 últimas conexiones, registrar, acceso al historial y atajos).
- Al abrir, el árbol muestra desplegado solo el último servidor usado, con la última base seleccionada.
- Al abrir la aplicación no se conecta nada: elija la conexión que necesite y sus ventanas vuelven a abrirse.
- Panel con todas las conexiones registradas, agrupadas por servidor. Doble clic o Enter conecta;
  clic derecho permite desconectar, editar, eliminar o registrar otra base. Admite varias abiertas a la vez
  y cada pestaña indica en cuál se ejecuta.
- Árbol de esquemas, tablas, vistas, vistas materializadas, secuencias y funciones; columnas, claves y DDL orientativo.
- Editor SQL con pestañas, resaltado, ejecución de la selección (Cmd/Ctrl+Enter o F5) y cancelación.
- Plantillas SELECT/INSERT/UPDATE/DELETE y constructor de consultas con uniones por clave foránea.
- EXPLAIN y EXPLAIN ANALYZE (revertido) con avisos de rendimiento; se pueden cancelar.
- Informes: actividad, bloqueos, tamaños, índices sin uso, caché, roles, extensiones, configuración.
- Carga de CSV (atómica) y exportación a CSV.
- Respaldo y restauración con `pg_dump` / `pg_restore` (deben estar instalados).
- Historial de consultas ejecutadas, con búsqueda. Oculta las contraseñas escritas tras `PASSWORD`.

## Versiones de PostgreSQL

Requiere 10 o posterior. Probado de extremo a extremo solo con **16**.

## Pruebas

```bash
cargo test
```

La prueba de integración necesita un servidor **desechable** (crea y borra esquemas y bases),
con usuario `postgres` sin contraseña en localhost:

```bash
PGMRT_TEST_PORT=5499 cargo test
```

## Estructura

- `app-core/`: conexión, catálogo, SQL, historial, análisis y transferencia de datos.
- `app-macos/`: interfaz de macOS.
- `app-egui/`: interfaz de Windows y Linux.

Los datos locales están en `~/Library/Application Support/PgManagerRT/` en macOS. La carpeta y las claves del llavero conservan el nombre anterior para no perder conexiones ni contraseñas.

## Instalar en macOS

`./instalar.sh` deja la aplicación en `dist/SQLManager-egui.app`. El llavero pregunta
una vez por cada versión instalada; con `cargo run`, una vez por cada compilación.

## Actualizaciones

Al abrir, si hay internet, la aplicación consulta la última versión publicada en este repositorio. Si hay una más nueva, avisa y pregunta antes de descargarla; comprueba la huella SHA-256 que publica GitHub y reemplaza la instalada. También se puede pedir en **Configuración → Buscar actualizaciones…**. Sin internet no muestra nada. La consulta no envía datos del usuario ni de sus bases.

## Idioma

La aplicación está en español e inglés. Al instalarla usa el idioma del sistema; se puede fijar en **Configuración → Idioma**, y el cambio se ve al volver a abrirla. Los textos se escriben en español en el código y su traducción está en `app-core/src/i18n_en.tsv`.

## Versiones para distribuir (1.1)

macOS usa la interfaz SwiftUI (`./build-macos.sh`); Windows y Linux, la de egui.
`./dist-mac.sh` crea el `.dmg`, `./dist-windows.sh` el paquete de Windows y
`./dist-linux.sh` (con Docker) el de Linux.
Las dos interfaces deben hacer lo mismo: cada cambio se aplica a ambas.

## Escritura de consultas

- **Parámetros**: escriba `:nombre` y al ejecutar se pide el valor (texto, `NULL` o sin comillas).
- **Buscar y reemplazar**: `⌘/Ctrl+F`; siguiente coincidencia con `⌘/Ctrl+G`.
- **Formatear**: `⇧⌘/Ctrl+F` o el botón «Formatear» (selección o toda la consulta). Cada cláusula en su línea, comas al principio, sangría de 2 espacios en subconsultas y uniones anidadas.
- **Favoritas**: guarde consultas con nombre.

## Menú «Herramientas»

- **Buscar en la base**: nombres, columnas, comentarios y código de vistas y funciones.
- **Comparar bases**: diferencias de estructura y script para igualarlas. El script no se ejecuta solo y los borrados van comentados. No compara disparadores, permisos ni tipos.
- **Ejecutar archivo de script**: en una transacción o sentencia a sentencia. No admite órdenes de `psql` ni `COPY … FROM stdin`.
- **Tamaños**, **extensiones** y **parámetros del servidor**.

Desde la ficha de una tabla, «Copiar a…» la lleva con sus datos a otra conexión abierta (sin claves foráneas, disparadores ni permisos). Para copiar una base completa use «Copias». Los resultados se pueden exportar como `INSERT` (copiar o archivo `.sql`).

## Imágenes en celdas

Doble clic en una celda (o «Ver celda» / «Ver») abre el visor. Si el valor es `data:image/…;base64,…` o un `bytea` con una imagen PNG, JPEG, GIF o BMP, se muestra como imagen; puede guardarla en un archivo.
