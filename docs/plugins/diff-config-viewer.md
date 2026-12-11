# Diff and config viewer

Quick Look for diffs and patches, and for YAML, TOML and XML files: coloured changes you can read unified or side by side, and a tree of a config you can fold and search. A plugin that ships with Folio (id `diff-config-viewer`, version 1.0.0); it is off until you turn it on. See [Plugins](../PLUGINS.md) for how plugins work.

## File types

- **Quick Look** draws `.diff`, `.patch`, `.yaml`, `.yml`, `.toml`, `.xml`.
- **Page icons** are drawn for the same kinds of file.
- It never claims a kind of file that holds secrets (`.env`, keys, certificates, key stores; see [ADR 0005](../decisions/0005-plugin-api.md)). The [Text viewer](text-viewer.md) no longer draws `.yaml`, `.yml`, `.toml` and `.xml`; this plugin does.

## What it asks for

- `read` (it can read the files Folio hands it, and nothing else). It has no network access and cannot change a file.

## What it shows

- **Diffs and patches** (`git diff`, `git format-patch`, `diff -u`):
  - Additions in green and deletions in red, with the line numbers of both sides, hunk headers, and notes such as "No newline at end of file".
  - A **file list** to jump to a file, with its added and removed lines; it follows the file at the top as you scroll. Renamed, new, deleted and binary files are marked.
  - **Unified** and **Side by side** views, and a **Raw** view. In the side-by-side view a run of deleted lines sits next to the lines that replace it.
  - Text that is not a unified diff is shown as plain text, with a note.
- **YAML, TOML and XML**:
  - A **Tree** to fold and unfold (**Expand all**, **Collapse all**), with the number of entries in each node; values are coloured by kind. The keyboard works on it: the arrows move, Right and Left open and close, Enter toggles.
  - A **Raw** view of the text, with line numbers.
  - **Copy path** (such as `servers.alpha.ports[1]`) and **Copy value** for the selected row.
  - Where a mistake is, with its line, when the file cannot be read; the file is then shown as text with that line marked.
- Search (Ctrl+F) with previous and next match, in the tree (keys and values, opening the way to a match) and in the text and diff views.
- The encoding of the text, in a menu (Auto, UTF-8, UTF-16 LE or BE, Windows-1252).

## Limits

- Reads files up to 32 MB with `readRange`, in pieces of 4 MB (waiting when the host says to slow down). A larger file shows its first 32 MB and says so.
- A tree is made only for files up to 8 MB; a larger one opens as Raw text. Only the rows in view are drawn, so a long diff or file scrolls smoothly; long lines are cut at 10,000 characters, the text and diff views show at most 700,000 rows and the tree stops at 300,000 rows (a note says when the text or diff is cut).
- Search marks at most 2,000 matches. Expand all opens at most 3,000 nodes, no deeper than 8 levels.
- The side-by-side view does not scroll sideways: a long line is cut at the edge of its half (use Unified or Raw to read it).
- The YAML reader covers everyday files: block and flow styles, block scalars (`|` and `>`), several documents, quoted and plain scalars. Anchors, tags and aliases are shown as text and not followed, and merge keys (`<<`) and complex keys are not resolved. A scalar is shown as written, not converted.
- The TOML reader covers the common syntax: tables, arrays of tables, dotted keys, inline tables, arrays and the four kinds of string; dates are shown as written.
- The XML reader shows elements, attributes (as `@name`) and text; comments, processing instructions and the DOCTYPE are skipped, custom entities are not expanded, and namespaces are not resolved.
- Context diffs and the "normal" diff format are not coloured.

## How it is built

A page (`index.html`) and three helpers, plain scripts with their own tests: `diff.js` (reads a unified diff into files, hunks and lines, and makes the rows of the two views), `config.js` (small readers for YAML, TOML and XML that make one tree, and the walk, path and search of it) and `encoding.js`. Text from a file is only ever put on the page with `textContent`, never as HTML.

Source: [`src-tauri/resources/plugins/diff-config-viewer/`](../../src-tauri/resources/plugins/diff-config-viewer/).

## Thumbnail

![Diff and config viewer page art](../../src-tauri/resources/plugins/diff-config-viewer/thumb.svg)

The page art is [`thumb.svg`](../../src-tauri/resources/plugins/diff-config-viewer/thumb.svg) (56 × 72, colour `#7c5cd6`); Folio draws the extension badge over it. It follows the other plugin thumbnails (same page outline and fold); it has not been added to the Penpot library yet.
