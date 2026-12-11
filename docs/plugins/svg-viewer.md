# SVG viewer

Quick Look for SVG files: zoom and pan, a background toggle, a size readout and a safe source view. A plugin that ships with Folio (id `svg-viewer`, version 1.0.0); it is off until you turn it on. See [Plugins](../PLUGINS.md) for how plugins work.

## File types

- **Quick Look** draws `.svg`.
- **Page icons** are drawn for `.svg`.

## What it asks for

- `read` (it can read the files Folio hands it, and nothing else). It has no network access and cannot change a file.

## What it shows

- **Image**: the drawing, fitted to the window. Zoom with the wheel (around the pointer), the `+` and `−` buttons or keys; drag or use the arrow keys to pan; `0` or **Fit** fits it to the window, `1` or the percentage button shows it at actual size, and a double click switches between the two.
- **Background**: checkerboard, light or dark, to see transparent areas and artwork of any colour.
- **Readout**: the `viewBox`, the `width` and `height` the file declares, the size it is drawn at, and the file's size.
- **Source**: the file's text as written, with an optional Wrap. It is only ever shown as text.

## Limits

- Reads at most 1 MB. A larger file is not drawn; the start of its source is shown with a note.
- A file the browser can't draw as a picture (or with no `<svg>` element) shows its source instead.
- Scripts in the file never run, and nothing it links to (images, fonts, stylesheets, other files) is loaded: the drawing is an `<img>` made from the file's own bytes as a `data:` address inside the plugin's sandbox. Animations and interactivity are therefore not shown.
- Zoom runs from 2% to 6400%.

## How it is built

A page (`index.html`) and a helper (`svg.js`, a plain script with its own tests) that decodes the bytes, reads the size the root `<svg>` declares, builds the `data:` address and does the zoom maths. It reads raw bytes with `readBytes`.

Source: [`src-tauri/resources/plugins/svg-viewer/`](../../src-tauri/resources/plugins/svg-viewer/).

## Thumbnail

![SVG viewer page art](../../src-tauri/resources/plugins/svg-viewer/thumb.svg)

The page art is [`thumb.svg`](../../src-tauri/resources/plugins/svg-viewer/thumb.svg) (56 × 72, colour `#e8590c`); Folio draws the extension badge over it. It was designed in Penpot, in Design System > Components > Thumbnails, in the row "Plugin thumbnails · bundled".
