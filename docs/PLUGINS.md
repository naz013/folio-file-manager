# Folio plugins

A plugin adds **actions** to the right-click menu and **previews** to Quick Look. It is a folder
of web files that runs in a sandbox and can do only what you allow. The reasoning is in
[ADR 0005](decisions/0005-plugin-api.md); a complete example is in
[`examples/plugins/text-tools`](../examples/plugins/text-tools).

## Installing

1. Open the Plugins screen (Settings › Manage plugins, or Ctrl+K and type "plugins"), and choose **Open folder** to see the plugins folder in a tab (**Show in Explorer** opens it in the system's file manager). Folio makes the plugins folder if it isn't
   there.
2. Copy a plugin folder into it. The folder's name is the plugin's id and must match `"id"` in the
   manifest (lower-case letters, digits and hyphens, up to 40 characters).
3. Choose **Reload**, then turn the plugin on. Folio lists what it asks to be allowed to do;
   nothing runs until you choose **Allow and turn on**.

A plugin turns itself off if its `version`, its permissions or any of its files change, so what
you approved is what runs. Folio hashes the manifest and every file it could serve when the
folder is read (at start and on **Reload**); a plugin edited in place needs approving again.
Turning it off, or removing its folder, forgets the approval. A `name` can't start like Folio or
a part of Windows, and its messages are shown as `Name (plugin): …`.

## Plugins that come with Folio

Some plugins ship inside the app (source in `src-tauri/resources/plugins/`, shown on the Plugins
screen as **Built in**). They are plugins like any other: they run in the same sandbox, are off until
you turn them on and read what they can do, and are checked file by file when served. A plugin of
the same id in your plugins folder replaces the built-in one, and has to be approved on its own
files.

The build hashes each built-in plugin's folder (the same rule as the digest of any plugin,
`src-tauri/src/plugin_digest.rs`, used by `build.rs`) and keeps the result inside the program. When
the app starts, a built-in plugin whose files on disk are not exactly those, or that the build did not
know, is listed as **damaged**: it shows the reason ("don't match the ones Folio shipped with,
reinstall Folio"), has no switch and serves nothing. So changing a built-in plugin in the install
folder is caught even before anyone has approved it. Your own plugins are not affected. This raises
the bar rather than closing the door: the digests live in the program, which sits in the same
install folder, so someone who can rewrite the program can rewrite them too. A signed installer
and an install folder only an administrator can write are what protect the program itself.

| Plugin                                                  | File types                                          | What it does                                                                               |
| ------------------------------------------------------- | --------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| [Text viewer](plugins/text-viewer.md)                   | text and code (`.txt`, `.ini`, `.py`, `.rs`…)       | Line numbers, wrapping, search; loads more of a large file as you scroll                   |
| [JSON viewer](plugins/json-viewer.md)                   | `.json`, `.geojson`, `.jsonld`, `.har`              | A tree to fold and search, pretty and raw views, where a syntax error is                   |
| [Markdown viewer](plugins/markdown-viewer.md)           | `.md`, `.markdown`, `.mdown`, `.mkd`                | Rendered safely, with search and a Source view                                             |
| [CSV viewer](plugins/csv-viewer.md)                     | `.csv`, `.tsv`                                      | A sortable, filterable table; the delimiter is found for you                               |
| [Log viewer](plugins/log-viewer.md)                     | `.log`, `.out`, `.err`                              | Levels in colour, filters, follows a growing file                                          |
| [Hex viewer](plugins/hex-viewer.md)                     | `.bin`, `.dat`, `.dll`, `.iso` and more             | Offsets, bytes and text, go to an offset, find bytes or text                               |
| [SVG viewer](plugins/svg-viewer.md)                     | `.svg`                                              | Zoom and pan, background toggle, viewBox readout, safe Source view                         |
| [Font viewer](plugins/font-viewer.md)                   | `.ttf`, `.otf`, `.woff`, `.woff2`                   | Editable sample, size waterfall, character overview, names and glyphs                      |
| [Office viewer](plugins/office-viewer.md)               | `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`           | Text and tables, sortable sheets, slide outline, all offline                               |
| [SQLite viewer](plugins/sqlite-viewer.md)               | `.sqlite`, `.sqlite3`, `.db`                        | Tables, views and indexes with schema and row counts; paged, searchable rows               |
| [Diff and config viewer](plugins/diff-config-viewer.md) | `.diff`, `.patch`, `.yaml`, `.yml`, `.toml`, `.xml` | Coloured unified or side-by-side diffs with a file list; foldable, searchable config trees |

Each plugin has a page in [`docs/plugins/`](plugins/) with its file types, what it asks for, what it
shows, its limits, how it is built and its thumbnail art. A new bundled plugin needs a page too: a test fails without one.

## The manifest

`plugin.json` in the plugin folder:

```json
{
  "id": "text-tools",
  "name": "Text tools",
  "version": "1.0.0",
  "description": "One line about it.",
  "api": 1,
  "entry": "index.html",
  "permissions": ["selection", "read", "notify"],
  "actions": [
    {
      "id": "count",
      "title": "Count words and lines",
      "kinds": ["file"],
      "extensions": ["txt", "md"],
      "multiple": true
    }
  ],
  "previews": [{ "id": "csv", "title": "CSV table", "extensions": ["csv"] }]
}
```

| Field         | Meaning                                                                             |
| ------------- | ----------------------------------------------------------------------------------- |
| `id`          | Same as the folder name.                                                            |
| `name`        | Shown on the Plugins screen and before its messages. Up to 60 characters.           |
| `version`     | Any text up to 20 characters. Changing it turns the plugin off until re-approved.   |
| `description` | Optional, up to 200 characters.                                                     |
| `api`         | The plugin API version, `1`. A higher number than Folio knows disables it.          |
| `entry`       | The page, an `.html` file in the folder. Default `index.html`.                      |
| `permissions` | What it asks for; see below. Default none.                                          |
| `actions`     | Menu items. At most 20. Needs the `selection` permission.                           |
| `previews`    | Quick Look pages. At most 10, and at most 20 file types claimed in all.             |
| `thumbnails`  | Pictures for kinds of file in the grid and lists. At most 10, 40 file types in all. |

An **action** has an `id` (lower-case letters, digits, `-`, `_`), a `title`, `kinds` (`"file"`,
`"folder"`; default `["file"]`), `extensions` (files only; none means any file) and `multiple`
(may run on several items at once; default one). It is offered when **every** selected item fits.

A **preview** has an `id`, a `title` and the `extensions` it draws. It replaces Quick Look's own
view for those files while the plugin is on. A preview opens on every such file you merely browse
to, so it may not claim kinds of file that hold secrets (`kdbx`, `pem`, `key`, `pfx`, `p12`,
`ppk`, `env`, `gpg`, `ovpn`, `rdp`, and a few more); an action may, because you run it on
purpose.

A **thumbnail** gives the files of some kinds a picture in place of the plain page icon:
`{ "extensions": ["json"], "image": "thumb.svg", "color": "#f59f00" }`. The `image` is an `.svg`,
`.png` or `.webp` file in the plugin's folder, drawn at 56 x 72 like Folio's own page icon (the page,
its folded corner, and what the file holds, with room for a badge in the lower left). Folio draws the
badge itself, with the file's extension on the `color` (`#rrggbb`; grey if left out). The picture is
a static image: it is not made from the file, can't run anything and is only shown while the plugin
is on. It takes the place of the system's picture for those kinds of file, which for text and data files is only a file-type icon; a plugin's art is shown instead. The artwork is
designed in Penpot (Design System > Components > Thumbnails, "Plugin thumbnails · bundled").

Unknown fields are ignored. Settings shows what is wrong with a manifest that can't be read.

## Permissions

| Permission  | Lets the plugin                                                             |
| ----------- | --------------------------------------------------------------------------- |
| `selection` | be told which files an action was run on, and ask again for them            |
| `read`      | read the start of the text of those files, and of the file it is previewing |
| `notify`    | show a short message (up to 200 characters, a few every few seconds)        |

A preview is always told the name and path of its file; reading it needs `read`. There is **no
permission to change, move or delete files**: in this version a plugin can only look and say.

## Where actions appear

Plugin actions are always the last group of the right-click menu, after Folio's own items and a
divider, under a heading Folio draws (**Plugins**). Each item names its plugin at the right, and a
screen reader says "<action>, from <plugin>". An action called "Move to Recycle Bin" is still
listed under that heading, as the plugin's: it never sits among Folio's own items. Names and
titles are one line of plain text (the manifest refuses line breaks and direction marks).

## Who made a preview

A plugin's preview fills Quick Look, and a plugin can draw anything on its page. So Folio always
draws a bar of its own under the page, which the plugin cannot draw over: "Preview by <name>", a
badge saying **Built-in plugin** (grey) or **Plugin** (amber, for one you installed), and a **Show
normally** button that puts Folio's own view of the file in its place. The name is the one in the
manifest, shown as plain text. The bar is a labelled group for screen readers.

## The sandbox

The page runs in an iframe with `sandbox="allow-scripts"` and nothing more. It has no cookies or
storage and no access to Folio's page, cannot open windows, submit forms or navigate away, and
its requests for scripts, data, images, fonts and frames are blocked except for its own files
(`connect-src 'none'`; images and fonts from itself or `data:`). On Windows, WebView2 is also
started with `--host-resolver-rules="MAP * ~NOTFOUND,EXCLUDE localhost,EXCLUDE *.localhost,EXCLUDE 127.0.0.1,EXCLUDE [::1]"`
so external DNS lookups (including `<link rel="dns-prefetch">` and `preconnect` hints, which bypass
`connect-src 'none'`) never leave the machine, and every plugin document sets
`<meta http-equiv="x-dns-prefetch-control" content="off">`. On macOS and Linux, WebKit has no
equivalent launch flag, so explicit DNS hints remain a small side channel there. WebRTC, which could
carry data out past the policy, is removed from the page and switched off for direct connections in
WebView2. Allow `read` only for plugins you trust. Its files come from its folder only, and only these types: `html`, `htm`,
`js`, `mjs`, `css`, `json`, `txt`, `md`, `svg`, `png`, `jpg`, `jpeg`, `gif`, `webp`, `woff2`, up to
5 MB each. All plugins are served from one address, so a plugin's page can load another plugin's scripts and
images; nothing a plugin holds is secret from another one that is on. Anything it needs from Folio
goes through the messages below. Treat a file's contents as
untrusted when you show them: set `textContent`, not `innerHTML`.

## Messages

Every message is an object with `folio: 1`. The page sends them with
`parent.postMessage(message, "*")` and listens with `window.addEventListener("message", …)`.

**The page says it is ready**, once loaded. Folio then sends the action or preview that opened it:

```js
parent.postMessage({ folio: 1, event: "ready" }, "*");
```

**Folio tells the page**

```js
{ folio: 1, event: "action", action: "count", paths: ["C:\\a.txt", "C:\\b.txt"] }
{ folio: 1, event: "preview", preview: "csv", path: "C:\\data.csv", name: "data.csv", size: 1200 }
```

An action's page lives while the plugin is on, after the first action; it gets one `action` event
for each run, in order. The files of the last five runs can be read, so runs that overlap don't
cut each other off. A preview's page is made when the file is shown and removed when Quick Look moves on.

**The page asks Folio** `{ folio: 1, id, method, params }` and gets `{ folio: 1, id, result }` or
`{ folio: 1, id, error }` (the error is a sentence):

| Method      | Params                                | Needs       | Result                                                              |
| ----------- | ------------------------------------- | ----------- | ------------------------------------------------------------------- |
| `selection` |                                       | `selection` | the paths of the files of the last action                           |
| `read`      | `{ path, encoding? }`                 | `read`      | `{ text, truncated, encoding, bom }`; start of a text file          |
| `readRange` | `{ path, offset, length, encoding? }` | `read`      | `{ text, start, end, size, encoding, bom }`; a piece of a text file |
| `readBytes` | `{ path, offset, length }`            | `read`      | `{ data, start, end, size }`; a piece of any file, as bytes         |
| `readImage` | `{ path, relative }`                  | `read`      | `{ mime, data }`; a raster image inside `path`'s folder only        |
| `notify`    | `{ message }`                         | `notify`    | `null`                                                              |

`read` works only for paths Folio gave the plugin in its last few `action` or `preview` events, for
a minute after each, at most 2 at once and 20 per 10 seconds, as text,
up to the size Quick Look reads, and not for files that are only in the cloud (the error then is
`Only in the cloud`). A call without its permission is answered with an error naming it.

`readRange` reads a piece of a text file, for pages that show a large file bit by bit. `offset` and
`length` are in bytes; `length` is at most 4 MB. The piece never holds half a character: if `offset`
falls inside one, `start` is the next character's byte, and if `length` would cut one, the piece
stops before it. `end` is where to ask for the next piece (`offset: end`), and `end >= size` means the
file is done. `size` is the file's size in bytes. It follows the rules of `read` (a file Folio gave
the plugin, the same limits on reads), and the files of a **preview** stay readable for as long as it
is open, not only for a minute. A file with NUL bytes (binary) is refused, unless it is UTF-16.

**Encodings.** `read` and `readRange` find a text file's encoding themselves and say which they
used: `encoding` is `utf-8`, `utf-16le`, `utf-16be` or `windows-1252`, and `bom` is true when the file
starts with a byte-order mark (which is not in `text`). A mark decides (UTF-8, UTF-16 LE, UTF-16 BE).
Without one, a file whose zero bytes sit in every other place (Latin text in UTF-16) is UTF-16, a file
that is not valid UTF-8 is Windows-1252, and anything else is UTF-8. A page can pass `encoding` to
choose one of the four instead; a mark of the encoding it chose is still skipped. Offsets stay bytes
in every encoding: in UTF-16 a piece starts and ends on a whole character (a surrogate pair is never
split), so `start` may be one or three bytes past `offset` and `end` one or three before `offset + length`; `end`
is still where the next piece starts. `readBytes` has no encoding. The text, JSON, Markdown and CSV
viewers show the one used in a menu and let a person choose another.

`readBytes` reads a piece of any regular file as bytes, for pages that show binary files. `offset` and
`length` are in bytes; `length` is at most 1 MB (less than a text piece, since bytes are raw), and
`offset` may be anywhere in the file, even past its end, which gives no bytes. `data` is a
`Uint8Array`; `start` is where it begins (the end of the file for an offset past it), `end` is where the
next piece starts and `size` is the file's size. It follows the rules of `read` and `readRange`: the
`read` permission, a file Folio gave the plugin, the same limits on reads, and not for a file that is
only in the cloud. It never reads a whole file: only ranges, so a plugin that wants more asks again.

## Writing one

Start from `examples/plugins/text-tools`: copy it into the plugins folder, change the id in the
folder name and `plugin.json`, and Reload. After changing a file, close and reopen Quick Look, or
turn the plugin off and on, to load the page again. The folder is read when you press Reload; the
files are read when the page loads.

## Limits of this version

- No way to change files, and no storage between runs.
- Files are served only as they were when you approved the plugin: Folio hashes each file it
  serves against that approval, so one changed afterwards (without Reload and approving again)
  is refused.
- A page that keeps sending more than 50 messages a second is turned off.
- Two extension points: actions and previews. Toolbar buttons and sidebar sections are not there.
- Plugins are not signed or reviewed, and there is no store; turn on only ones you trust.
