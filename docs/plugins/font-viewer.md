# Font viewer

Quick Look for fonts: editable sample text, a waterfall of sizes, an overview of the characters a font has, and its names and glyph count. A plugin that ships with Folio (id `font-viewer`, version 1.0.0); it is off until you turn it on. See [Plugins](../PLUGINS.md) for how plugins work.

## File types

- **Quick Look** draws `.ttf`, `.otf`, `.woff` and `.woff2`.
- **Page icons** are drawn for `.ttf`, `.otf`, `.woff` and `.woff2`.

## What it asks for

- `read` (it can read the files Folio hands it, and nothing else). It has no network access and cannot change a file.

## What it shows

- **Sample**: your own text (edit it in the bar; **Reset** brings back the default) at a size you choose, then the capitals, lower case, digits and punctuation.
- **Waterfall**: the same text at 12, 14, 16, 18, 20, 24, 30, 36, 48, 60 and 72 px.
- **Characters**: a block at a time (Basic Latin, Latin-1, Greek, Cyrillic, symbols, kana, CJK and more), listing only the characters the font has, each with its code point, and how many of the block it covers.
- **Details**: family, style, full and PostScript names, version, glyph count, outline type (TrueType or CFF), format, number of tables and file size.

## Limits

- Reads at most 16 MB (Folio lets a plugin read 20 pieces of 1 MB every 10 seconds). A larger font is not loaded.
- The browser decides whether a file is a usable font. If it refuses (a damaged file, or a collection such as `.ttc`), the details that could be read are shown with a note.
- Names, glyph count and characters come from the font's own tables. A `.woff2` file's tables are packed with Brotli, so they are read only when the browser can unpack Brotli; otherwise the font is still drawn, but the details and the overview's gap marks are missing.
- Variable-font axes, OpenType features and colour glyph tables are not shown.
- Font text is only ever put on the page as text, and the font is drawn under a name of the viewer's own, never the file's.

## How it is built

A page (`index.html`) and a helper (`font.js`, a plain script with its own tests) that finds a file's tables (`.ttf`, `.otf`, `.woff`, `.woff2`), reads the `name`, `maxp` and `cmap` tables and groups characters into blocks. It reads raw bytes with `readBytes` and hands them to the browser's `FontFace`, which loads them from memory, so nothing is fetched.

Source: [`src-tauri/resources/plugins/font-viewer/`](../../src-tauri/resources/plugins/font-viewer/).

## Thumbnail

![Font viewer page art](../../src-tauri/resources/plugins/font-viewer/thumb.svg)

The page art is [`thumb.svg`](../../src-tauri/resources/plugins/font-viewer/thumb.svg) (56 × 72, colour `#7048e8`); Folio draws the extension badge over it. It was designed in Penpot, in Design System > Components > Thumbnails, in the row "Plugin thumbnails · bundled".
