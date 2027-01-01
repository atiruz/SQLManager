# SQLManager

**English** · [Español](README.es.md)

Desktop PostgreSQL manager written in Rust.

## Download version 1.1 (rev. 261231)

| System | Direct download | Installation |
|---|---|---|
| macOS (Apple Silicon) | [SQLManager-1.1-macos-arm64.dmg](https://github.com/atiruz/SQLManager/releases/download/v1.1/SQLManager-1.1-macos-arm64.dmg) | Open and drag to Applications |
| Windows (64-bit) | [SQLManager-1.1-windows-x64.exe](https://github.com/atiruz/SQLManager/releases/download/v1.1/SQLManager-1.1-windows-x64.exe) | No installation: just open it |
| Linux (x86_64) | [SQLManager-1.1-linux-x86_64](https://github.com/atiruz/SQLManager/releases/download/v1.1/SQLManager-1.1-linux-x86_64) | `chmod +x SQLManager-1.1-linux-x86_64` and run |

[All releases](https://github.com/atiruz/SQLManager/releases)

- The programs are not signed by Apple or Microsoft. On macOS, the first time:
  System Settings → Privacy & Security → “Open Anyway”.
- Linux needs glibc 2.36 or later (Debian 12, Ubuntu 23.04, Fedora 37),
  OpenSSL 3, libdbus and GNOME Keyring or KWallet.
- Backups use `pg_dump` and `pg_restore`; SSH tunnels use `ssh`.

## Screenshots

| Welcome screen | Query results |
|---|---|
| ![Welcome screen](img/01-welcome.jpg) | ![Query results](img/02-query-results.jpg) |

| Table columns | Database diagram |
|---|---|
| ![Table columns](img/03-table.jpg) | ![Database diagram](img/04-diagram.jpg) |

Taken on macOS with sample data. To add more, save them in [img/](img/) and link them here.

## Build

```bash
cargo run
```

## Interfaces

The project is a Cargo workspace: the logic lives in `app-core` and there are three interfaces.

| Folder | For | How to build |
|---|---|---|
| `app-egui` | Windows and Linux (egui) | `cargo run` or `./instalar.sh` |
| `app-macos` | macOS, SwiftUI (UniFFI) | `./build-macos.sh` |
| `app-desktop` | Iced experiment, not distributed | `cargo run -p app-desktop` |

`app-macos` (SwiftUI) follows the layout of the egui interface; the details are in
[FUNCIONES.md](FUNCIONES.md) (in Spanish). `app-desktop` (Iced) covers daily use, without that layout.

## Features

- ⌘K searches actions, registered databases and objects of the active database. The same actions are in the
  macOS menu bar.
- Right-click a server or database → “Color” to tell them apart (in the tree, the window bar and a
  stripe under the top bar).
- Each connection is called “database on server”; renaming the server updates its connections.
- In a query, Ctrl+Space lists tables, views, functions, sequences and types; where a column goes
  (`WHERE`, `ON`, `SELECT`, `ORDER BY`…) it lists the columns of the tables in the query, with their alias if
  there are several. The list is filtered as you type and you choose with the arrows, Enter, Tab or the mouse.
  After `alias.` it offers its columns.
- Light, dark or system theme.
- Saved connections (local SQLite); passwords in the system keychain.
- Editing a registration (connection, options, SSL, tunnel) with a connection test and server name.
- Connect and Disconnect buttons for the selected database, and a registration manager per
  server: register or remove databases, detect the ones that no longer exist, edit or remove the server.
- “Database” menu with registration, connection, creating and dropping databases, and object templates.
- Grid: sort by column, filter, group by several columns, count/sum/average/minimum/
  maximum per group and total, hideable columns and a cell viewer (text, JSON, hexadecimal, image).
- Edit table data (with SQL preview), table designer, users and permissions,
  activity and locks, and maintenance (ANALYZE, VACUUM, REINDEX).
- Each object opens in its own window: columns (primary key, foreign, unique, not null, default
  value and description), foreign keys, constraints, indexes, triggers and DDL.
- At the bottom, the list of windows: the queries of each database and the open objects. The × of each object (or the middle mouse button) closes its window. Queries go in
  numbered tabs: ⌘/Ctrl+N creates one; right-click (or double-click) to rename or delete.
- Under the query tabs you see rows, notices (NOTICE) and errors of each run.
- Only results with rows are shown. “Keep results” accumulates those of each run (up to 20).
- Keyboard templates (“Templates…” button): for example `s*` and a space types `SELECT * FROM `.
- Results go in a separate tab by default.
- Disconnecting closes the windows of that connection; they open again when you reconnect.
- The DDL of views, tables and types is shown with the same format as queries; functions, as they are.
- “Settings” exports and imports connections, query tabs, open object windows, templates, favorites and preferences in a JSON file without
  passwords. Importing never replaces: if there is already a connection to the same server and database, it receives the queries
  and windows of the file. “Import” also reads the `.reg` file of the previous application; passwords are typed
  once per server (“Passwords by server”). To convert a file without opening the application:
  `cargo run --example convertir -- source.reg destination.json`.
- “Users” (or right-click on the server) opens as an internal window, as does each user or group being
  edited, and manages the roles of a server: users and groups with their
  attributes, membership and `CONNECT` to each database. It does not modify `pg_hba.conf` (which hosts may connect).
- Sequences open in “Sequence”: next value, start, increment, limits, cache, cycle, owner,
  description, schema and name. “Compile” shows the SQL and runs it in a transaction on confirmation.
- In the DDL, types are upper case and `character varying` is written `VARCHAR`. Functions appear with one
  argument per line, `$body$`, `LANGUAGE` at the end and the PL/pgSQL body indented by blocks. Formatting only
  changes spaces and letter case in the body; if anything else would differ, the body is shown as is.
- Functions and procedures open in “Code”: they are edited and “Compile” (F9 or ⌘/Ctrl+F9) tests them in a
  transaction that is rolled back; only “Confirm and save” changes them. PL/pgSQL checks the syntax, not that
  the tables and columns used inside exist.
- The DDL and the editor color keywords, types, functions, operators, strings, numbers,
  comments and database objects, also inside function bodies.
- In results, numbers are aligned to the right, booleans are checkboxes (checked, empty or a dash for NULL)
  and each column fits its content. Double-click edits the cell; the row is saved with “Confirm”
  (⌘/Ctrl+S) or discarded with “Cancel”. With a cell selected, the arrows move to the neighbouring ones and Enter (or double-click) edits it; “NULL” empties only that cell. Rows can be added, deleted and reloaded. It requires the
  result to come from a single table and include its primary key.
- “View cell” recognizes JSON and XML; XML is shown indented and colored, and “Text” leaves it as stored.
  In the XML tab you can check that it is well formed and validate it against an XSD schema of your choice; errors
  show line and column. What the schema asks for with `include`/`import` is gathered automatically (also if it is in ISO-8859-1,
  in another folder, or is listed as a web address and there is a file with that name); nothing is ever downloaded. If the XML
  declares no namespace and the schema has one, it is validated with the schema's and you are told.
- In the tree, a click selects the object and a double-click opens it.
- Each object in the tree has its icon (functions distinguish value, `SETOF`/`TABLE` set and procedure).
  Names are cut to the panel width and the full one appears on hover.
- “Search database or object” jumps to the match as you type; Enter and Shift+Enter go through the others.
- Groups appear collapsed except the one of the selected row; the “Group” header reverses their order.
- F9 runs the query; with text selected, only that. ⌘/Ctrl+D puts the results below or in a tab.
- In the grid you group by dragging headers; the window of tables and views has a Data section.
- The editor numbers the lines and, when you type `alias.` or `table.`, suggests the columns.
- In the editor, database objects are underlined: ⌘+click or Ctrl+click opens them.
- Excel: export (.xlsx) the view or the whole query, and import from .xlsx/.xls/.ods or CSV.
- Each tab uses its own database session. On reopening, the tabs and their
  SQL are restored.
- Per-connection options: limit when browsing tables, maximum rows in the grid and transaction
  mode with Commit/Rollback (CSV loading uses its own connection and is not part of it).
- SSH tunnel with the system OpenSSH client: key, passphrase, password or agent.
- Tunnel through an HTTP proxy (`CONNECT` method), with or without user and password. The proxy must allow reaching the
  PostgreSQL port; proxy credentials travel unencrypted, so enabling SSL is advisable.
- Database diagram (right-click a schema, “Tools” menu or ⌘/Ctrl+K): tables, columns, keys and
  relations laid out automatically, with zoom. Double-click a table to open it.
- SSL: disable, prefer, require, verify-full.
- Wizard to register one database, several or all those of a server, with system objects
  optional.
- With no open connection a welcome screen is shown (last 10 connections, register, access to history and shortcuts).
- On opening, the tree expands only the last server used, with the last database selected.
- Opening the application connects to nothing: choose the connection you need and its windows open again.
- Panel with all registered connections, grouped by server. Double-click or Enter connects;
  right-click to disconnect, edit, delete or register another database. Several can be open at once
  and each tab shows which one it runs on.
- Tree of schemas, tables, views, materialized views, sequences and functions; columns, keys and indicative DDL.
- SQL editor with tabs, highlighting, running the selection (Cmd/Ctrl+Enter or F5) and cancellation.
- SELECT/INSERT/UPDATE/DELETE templates and a query builder with joins by foreign key.
- EXPLAIN and EXPLAIN ANALYZE (rolled back) with performance warnings; they can be canceled.
- Reports: activity, locks, sizes, unused indexes, cache, roles, extensions, settings.
- CSV loading (atomic) and CSV export.
- Backup and restore with `pg_dump` / `pg_restore` (they must be installed).
- History of executed queries, with search. It hides passwords written after `PASSWORD`.

## PostgreSQL versions

Requires 10 or later. Tested end to end only with **16**.

## Tests

```bash
cargo test
```

The integration test needs a **disposable** server (it creates and drops schemas and databases),
with user `postgres` without a password on localhost:

```bash
PGMRT_TEST_PORT=5499 cargo test
```

## Structure

- `app-core/`: connection, catalog, SQL, history, analysis and data transfer.
- `app-macos/`: macOS interface.
- `app-egui/`: Windows and Linux interface.

On macOS, local data is in `~/Library/Application Support/PgManagerRT/`. The folder and the keychain keys keep the previous name so that no connections or passwords are lost.

## Install on macOS

`./instalar.sh` leaves the application in `dist/SQLManager-egui.app`. The keychain asks
once for each installed version; with `cargo run`, once for each build.

## Updates

On opening, if there is internet access, the application checks the latest release published in this repository. If there is a newer one, it tells you and asks before downloading it; it verifies the SHA-256 digest published by GitHub and replaces the installed one. You can also ask for it in **Settings → Check for updates…**. Without internet it shows nothing. The check sends no data about the user or their databases.

## Language

The application is available in Spanish and English. When installed it uses the system language; it can be set in **Settings → Language**, and the change applies when the application is opened again. Texts are written in Spanish in the code and their translation is in `app-core/src/i18n_en.tsv`.

## Distributable builds (1.1)

macOS uses the SwiftUI interface (`./build-macos.sh`); Windows and Linux use the egui one.
`./dist-mac.sh` creates the `.dmg`, `./dist-windows.sh` the Windows package and
`./dist-linux.sh` (with Docker) the Linux one.
Both interfaces must do the same: every change is applied to both.

## Writing queries

- **Parameters**: write `:name` and the value is asked for when running (text, `NULL` or without quotes).
- **Find and replace**: `⌘/Ctrl+F`; next match with `⌘/Ctrl+G`.
- **Format**: `⇧⌘/Ctrl+F` or the “Format” button (selection or whole query). Each clause on its own line, leading commas, 2-space indentation in subqueries and nested joins.
- **Favorites**: save queries with a name.

## “Tools” menu

- **Search the database**: names, columns, comments and code of views and functions.
- **Compare databases**: structure differences and a script to make them equal. The script does not run by itself and drops are commented out. It does not compare triggers, permissions or types.
- **Run script file**: in one transaction or statement by statement. It does not accept `psql` commands or `COPY … FROM stdin`.
- **Sizes**, **extensions** and **server parameters**.

From a table's window, “Copy to…” takes it with its data to another open connection (without foreign keys, triggers or permissions). To copy a whole database use “Copies”. Results can be exported as `INSERT` (copy or `.sql` file).

## Images in cells

Double-click a cell (or “View cell” / “View”) to open the viewer. If the value is `data:image/…;base64,…` or a `bytea` holding a PNG, JPEG, GIF or BMP image, it is shown as an image; you can save it to a file.
