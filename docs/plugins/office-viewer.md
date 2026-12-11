# Office viewer

Quick Look for Word, Excel, PowerPoint and OpenDocument files, without an office suite: text with headings, lists and tables, sheets you can sort and filter, and a slide-by-slide outline. A plugin that ships with Folio (id `office-viewer`, version 1.0.0); it is off until you turn it on. See [Plugins](../PLUGINS.md) for how plugins work.

## File types

- **Quick Look** draws `.docx`, `.xlsx`, `.pptx`, `.odt` and `.ods`.
- **Page icons** are drawn for the same five extensions.

## What it asks for

- `read` (it can read the files Folio hands it, and nothing else). It has no network access and cannot change a file.

## What it shows

- **`.docx` and `.odt`**: headings, paragraphs, bulleted and numbered lists (with nesting) and tables, as plain text.
- **`.xlsx` and `.ods`**: one tab per sheet. Click a column header to sort (numbers by value, then text; click again to reverse, a third time to clear). The filter box keeps the rows with a cell that contains the text. Rows appear 500 at a time. Dates are shown as `YYYY-MM-DD`, and a formula shows the value it last had.
- **`.pptx`**: each slide in order, with its title, its text (indented by outline level) and its tables.

## Limits

- Reads at most 16 MB. A larger file is not opened.
- A document's parts may unpack to at most 24 MB each and 64 MB together, and a part may hold at most 1,000,000 XML elements, so a "zip bomb" is refused rather than loaded. Encrypted and ZIP64 files are refused.
- Up to 20,000 rows × 256 columns (500,000 cells) per sheet, 20,000 blocks of text per document, 500 slides; a note says when something was cut.
- Fonts, colours, images, charts, comments, headers, footers, speaker notes and formatting are not shown. Old binary `.doc`, `.xls` and `.ppt` files are not handled.
- Number formats other than dates are not applied: a cell shows its stored value.
- Text from a file is only ever put on the page with `textContent`, never as HTML, and the XML reader does not expand custom entities.

## How it is built

A page (`index.html`) and a helper (`office.js`, a plain script with its own tests) that reads the ZIP directory, unpacks parts with a size cap, parses the XML with a small reader of its own and turns each format into plain data. It reads raw bytes with `readBytes` and unpacks them with the browser's `DecompressionStream`, so nothing is fetched.

Source: [`src-tauri/resources/plugins/office-viewer/`](../../src-tauri/resources/plugins/office-viewer/).

## Thumbnail

![Office viewer page art](../../src-tauri/resources/plugins/office-viewer/thumb.svg)

The page art is [`thumb.svg`](../../src-tauri/resources/plugins/office-viewer/thumb.svg) (56 × 72, colour `#2b6cb0`); Folio draws the extension badge over it. It follows the other plugin thumbnails (same page outline and fold); it has not been added to the Penpot library yet.
