# SQLite viewer

Quick Look for SQLite databases: tables, views and indexes with row counts and schema, and the rows of each table to page through and search, read only. A plugin that ships with Folio (id `sqlite-viewer`, version 1.0.0); it is off until you turn it on. See [Plugins](../PLUGINS.md) for how plugins work.

## File types

- **Quick Look** draws `.sqlite`, `.sqlite3`, `.db`.
- **Page icons** are drawn for `.sqlite`, `.sqlite3`, `.db`.

## What it asks for

- `read` (it can read the files Folio hands it, and nothing else). It has no network access and cannot change a file.

## What it shows

- A list of the tables, views, indexes and triggers, each table with its row count (`1,234+` when it counted only the first part of a very large table).
- **Rows** of a table, 100 at a time, with column names and declared types. The rowid is shown first when the table has no `INTEGER PRIMARY KEY`. Blobs show their size and first bytes; long text is cut.
- **Search** over every cell of the table (any case), with a Stop button; the matches are paged like rows.
- **Schema** of any object: its columns and the `CREATE` statement exactly as stored.
- The file's size, page size, page count and text encoding (UTF-8, UTF-16 LE or BE). A database in write-ahead log mode says that changes still in the `-wal` file are not shown.
- A file that is not a SQLite database (or is encrypted) gets a plain message, and the **Show normally** button under the page opens Folio's own view of it.

## Limits

- Reads the file's pages with `readBytes` in pieces of at most 1 MB and keeps at most 8 of them in memory; it never loads a whole database.
- It reads the file format itself and runs no SQL: views, virtual tables (such as full-text indexes) and triggers show their schema but have no rows.
- Row counts walk at most 300 stretches of a table's pages; the rest is counted when you page on. Searching looks at the first 200,000 rows of a table and keeps at most 5,000 matches, and says when it stopped early.
- Only the first 64 KB of a row is loaded: a value further into a huge row shows `…`. Blob sizes are always right.
- A damaged database ends in a message, not a hang.

## How it is built

A page (`index.html`) and a helper (`sqlite.js`, a plain script with its own tests). The helper reads the header, B-tree pages, records and overflow pages from `readBytes` results (`Uint8Array`s), and never builds HTML: the page shows every name and value with `textContent`.

Source: [`src-tauri/resources/plugins/sqlite-viewer/`](../../src-tauri/resources/plugins/sqlite-viewer/).

## Thumbnail

![SQLite viewer page art](../../src-tauri/resources/plugins/sqlite-viewer/thumb.svg)

The page art is [`thumb.svg`](../../src-tauri/resources/plugins/sqlite-viewer/thumb.svg) (56 × 72, colour `#0f7b8a`); Folio draws the extension badge over it. It was designed in Penpot, in Design System > Components > Thumbnails, in the row "Plugin thumbnails · bundled".
