# Folio on Product Hunt

Everything to paste into the submission form, plus replies, social posts and a checklist.
Claims below match release v1.1.0.

## Submission form

**Name** (40 max)

```
Folio
```

**Tagline** (60 max). First one recommended.

```
A calm file manager with undo, tags and safe cleanup
```

Alternatives:

```
Fast, calm file manager with tabs, tags and safe cleanup
```

```
The file manager that asks first and lets you undo
```

**Description** (500 max)

```
Folio is a free, open-source file manager for Windows, macOS and Linux. Tabs, color tags, a command palette, Quick Look and a clipboard shelf, plus undo for moves, renames and, on Windows and Linux, deletes. A space breakdown shows what fills your drive, and cleanup only suggests: you review the list, and files go to the Recycle Bin or Trash. No account, no ads. Built with Tauri and Rust.
```

**Links**

- Website: https://naz013.github.io/folio-file-manager/
- Download: https://github.com/naz013/folio-file-manager/releases/latest
- GitHub: https://github.com/naz013/folio-file-manager

**Topics:** Productivity, Open Source, Windows (pick the closest matches the form offers)

**Pricing:** Free

## Images

Upload the thumbnail, then the gallery in this order.

| File                             | Headline                            |
| -------------------------------- | ----------------------------------- |
| `thumbnail.png` (240×240)        | App icon                            |
| `gallery/01-hero.png` (1270×760) | A calm place for your files         |
| `gallery/02-space.png`           | See what fills your drive           |
| `gallery/03-cleanup.png`         | Cleanup that only suggests          |
| `gallery/04-quicklook.png`       | Press Space to look inside          |
| `gallery/05-palette.png`         | Jump anywhere with Ctrl+K           |
| `gallery/06-tags.png`            | Color tags that work across folders |
| `gallery/07-dark.png`            | Two panes, dark theme               |

The untouched app captures are in `screenshots/` (2560×1600) for a website, press or social.
All files and folders in them are made-up demo data.

A video is optional and not included. A 40–60 second screen recording works well: browse,
tag, delete, Ctrl+Z, open the space breakdown, review cleanup.

## Maker's first comment

Fill in the bracketed line in your own words before posting.

```
Hi Product Hunt! I'm Nazar, and I made Folio.

[One or two sentences: what annoyed you about your file manager, and what made you start.]

What I wanted was a file manager that stays out of the way and is hard to lose files with:

• Delete goes to the Recycle Bin or Trash, and Ctrl+Z undoes moves and renames, plus deletes on Windows and Linux (on macOS, use Finder's Put Back)
• A name clash asks you what to do
• Cleanup only suggests. You review the list before anything moves
• Tabs, color tags, Ctrl+K, Quick Look on Space, and a shelf that collects files from several folders and pastes them at once

It's free and open source (AGPL-3.0), with no account. It's built with Tauri and Rust, and the Windows installer is about 5 MB.

One thing to know before you install: the installers aren't code-signed yet, so Windows and macOS will warn you the first time.

I'd love to hear where it gets in your way. What does your current file manager do that you couldn't live without?
```

Delete the "aren't code-signed" line if you sign the builds before launch.

## Replies to likely questions

**How is it different from Explorer / Finder?**

```
Mostly safety and calm: undo for file operations, a review step before any cleanup, color tags and a space breakdown in the same window, and the same interface on Windows, macOS and Linux.
```

**Why not Files, OneCommander or Directory Opus?**

```
They're good tools. Folio aims to be simpler than the power-user managers and runs on all three desktop systems. If you need FTP or scripting, Folio isn't the right pick today.
```

**Is it safe to trust with my files?**

```
Deletes go to the Recycle Bin or Trash, moves and renames can be undone, and conflicts ask first. The source is public. It's still a young app, so keep your backups, as with any file manager.
```

**Does it collect data?**

```
There's no account and no telemetry. It checks GitHub for updates once a day, which you can turn off in Settings.
```

**Why does Windows say "Windows protected your PC"?**

```
The installer isn't code-signed yet. You can check the source and build it yourself, or choose More info, then Run anyway.
```

**Can I extend it?**

```
Yes. Plugins are small sandboxed web pages that add actions and previews. Several viewers come built in (CSV, JSON, Markdown, Office documents, SQLite and more), off until you turn them on.
```

## Social posts

Post after the launch page is live. Ask for feedback, not upvotes: Product Hunt's rules forbid
asking for votes.

**X / Mastodon / Bluesky**

```
Folio is on Product Hunt today: a calm, open-source file manager for Windows, macOS and Linux, with undo for moves and renames. I'd love your feedback: [launch link]
```

**LinkedIn / Reddit**

```
I built Folio, a free file manager with tabs, color tags, a space breakdown and cleanup that never deletes permanently. It's on Product Hunt today, and I'm looking for honest feedback, especially on what's missing: [launch link]
```

## Checklist

### Before you schedule

- [ ] Sign the Windows build and sign and notarize the macOS build (see `docs/RELEASING.md`).
      The repository has no signing secrets, so v1.1.0 is expected to trigger SmartScreen and
      Gatekeeper warnings. This is the biggest risk to launch-day installs.
- [ ] Install v1.1.0 from the release page on a clean Windows machine.
- [ ] Open the app on a real Mac and a real Linux desktop. If you can't, say "Windows first,
      macOS and Linux in beta" in the description and comment.
- [ ] Check the website's download button and the README link.
- [ ] Use a personal Product Hunt account. New accounts must wait a week before posting.
- [ ] Set the repository's website field to the landing page (it is empty).

### Launch day

- [ ] Schedule for 12:01 a.m. Pacific, ideally Tuesday to Thursday, away from the late-December
      holidays.
- [ ] Post the first comment as soon as the page is live.
- [ ] Answer every comment the same day.
- [ ] Share the link and ask for feedback.
- [ ] Turn good bug reports into GitHub issues.
