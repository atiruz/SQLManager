# Features by platform

**English** · [Español](FUNCIONES.md)

macOS (SwiftUI), Windows and Linux (egui).

## Layout and windows
- [x] Query tabs at the bottom; window bar at the bottom (one per database and per object); options at the top
- [x] Objects as internal windows, not floating ones
- [x] F9 (and F5, ⌘↩) runs everything or the selection
- [x] Results in a tab or in the same window (⌘D)
- [x] Keep all results or only the last one
- [x] Close tabs with the middle mouse button
- [x] Confirmation when closing the application, with a notice of what would be lost
- [x] Interface in Spanish or English, following the system or the settings
- [x] Notice of new versions, with download and installation
- [x] Ctrl+Space offers the columns of the tables in the query
- [x] Light / dark theme

## Tree and start
- [x] Welcome screen with the last 10 connections; it does not connect by itself
- [x] Port 5432 hidden; icons by type of object and of function
- [x] On startup, expand only the last server and select the last database
- [x] The filter searches objects and jumps to the match as you type
- [x] Register a whole server (all its databases)
- [x] Connections are called “database on server”, with no alias of their own

## Editor
- [x] Colors, autocomplete, Ctrl+Space, templates on pressing space, formatting
- [x] Line numbers
- [x] Underlined objects and ⌘+click to open them
- [x] Template editor
- [x] `:p` parameters, plan and analysis (EXPLAIN), favorites
- [x] Export the whole result of a query or of a table

## Data
- [x] In-cell editing with confirm/cancel, add, delete, export
- [x] Selected row and cell highlighted; centered checkboxes; reload the row
- [x] Group by dragging columns, collapsed groups, sums and counts
- [x] View a cell as text, hexadecimal or image (base64)
- [x] Import CSV and Excel

## Objects and administration
- [x] Columns, keys, indexes, dependencies, colored DDL and data
- [x] Edit and compile functions with syntax checking
- [x] Edit and compile sequences
- [x] Users and groups (create, edit, delete, table permissions), as internal windows
- [x] Table designer (create and modify)
- [x] Import (.reg, .json) and export the configuration
- [x] Colors by server and by database
- [x] Analysis, copies, tools and server activity
- [x] ⌘K command palette
- [x] Create and drop databases; “New object” templates
- [x] Registration manager (in batch, by server)
- [x] Passwords by server, also after importing
- [x] SSH and HTTP proxy tunnels
- [x] Database diagram by schema
- [x] Cancel queries, plans and analyses
