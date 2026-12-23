# Markdown Writer

A desktop Markdown editor written in Rust, built on [egui](https://github.com/emilk/egui)/eframe. It looks and feels like a word processor: you write with real bold, italic, headings, lists and tables, and the Markdown symbols stay hidden. The file on disk is still plain Markdown.

![Visual editing mode](shots/live.png)

## Features

- **Three views** (switch with `Cmd/Ctrl + /` or the View menu):
  - **Visual**: WYSIWYG editing with the Markdown symbols hidden. The cursor steps over them, and Backspace and Delete handle them for you.
  - **Markdown source**: the raw text with light syntax colouring. Line numbers can be toggled from the View menu in both editable views.
  - **Reading**: the finished page, read-only.
- **Formatting**: bold, italic, strikethrough, inline code, links, headings 1–4, bulleted, numbered and to-do lists, quotes, code blocks and divider lines.
- **Lists that behave like a word processor**: Enter continues a list and ends it on an empty item. Tab and Shift+Tab nest and un-nest items. Clicking a check box ticks a to-do item.
- **Tables**: insert a table and type in its cells. Text wraps inside each cell, columns share the page width, and the `:-:` alignments are followed. Tab, Shift+Tab and the arrow keys move between cells, Enter adds a row (or leaves the table from an empty last row), and the Insert menu adds and deletes rows and columns. The View menu can limit the lines per cell and set a smallest font size; a table that still doesn't fit scrolls sideways. In the PDF, tables always fit the page.
- **Pictures**: insert PNG, JPEG or GIF images, which are shown inline.
- **Find and replace**: a find bar above the page highlights every match as you type and counts them. It can match case or whole words only, and replaces one match at a time or all of them. It searches the current tab.
- **Undo and redo**: takes back any change, typed or made with the toolbar, menus, list keys or find and replace. Typing is undone a word at a time. Each tab has its own history.
- **Outline panel**: lists the document's headings. Click one to jump to it.
- **Export**
  - **PDF** (A4): uses the same layout as the screen, with the real fonts embedded so text stays sharp and selectable. The PDF writer is part of this project, with no external PDF library.
  - **Web page**: a self-contained HTML file.
- **Appearance**: light and dark themes, sans-serif (default) or serif font, and a text size from 12 to 26. Proper bold and italic faces are loaded from the system fonts (Georgia and similar on macOS and Windows, DejaVu or Liberation on Linux). If none are found, egui's built-in font is used.
- **Tabs**: open several documents at once, each in its own tab with its own cursor, undo history and scroll position. Opening a Markdown file while the app is running sends it to the existing window; a file that's already open switches to its tab. A dot marks a tab with unsaved changes. Middle-click or × closes a tab, and quitting asks about each unsaved document in turn.
- **Files**: Windows line endings are kept as found, and older (Windows-1252 or UTF-16) files are read with their accents and saved as UTF-8. New, Open (several files at once), Save, Save As, a recent documents list (the last 10), drag-and-drop to open, and a warning before unsaved changes are lost.
- **Automatic saving** (off by default; File menu): writes an edited file two seconds after you stop typing, at least every ten seconds while you type, and when you leave the window, close the tab or quit. A new document has to be saved once first, to choose its file. If another program changed, moved or deleted the file in the meantime, it is not overwritten: the status bar says so, and saving it yourself keeps your version.

## Building and running

You need a recent stable Rust toolchain.

```sh
cargo run --release                 # opens with a sample document
cargo run --release -- notes.md     # opens a file
cargo run --release -- a.md b.md    # opens each file in its own tab
```

The binary is `target/release/markdown-writer`.

### Windows installer

With [Inno Setup](https://jrsoftware.org/isinfo.php) 6 or later installed:

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

This builds the release binary and writes `target\installer\MarkdownWriter-<version>-setup.exe`, taking the version from `Cargo.toml`. The installer is defined in [`installer/markdown-writer.iss`](installer/markdown-writer.iss). It installs for the current user without administrator rights, or for everyone if chosen. It adds a Start menu shortcut and, optionally, a desktop shortcut and an "Open with" entry for `.md` and `.markdown` files. It can be removed from Windows Settings like any other app.

### Mac app

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin   # once
sh installer/build-mac.sh
```

This builds a universal `Markdown Writer.app` (Apple silicon and Intel) and a disk image, `target/mac/MarkdownWriter-<version>-mac.dmg`, taking the version from `Cargo.toml`. The app registers itself for `.md`, `.markdown` and `.mdown` files, so they can be opened from Finder by double-clicking (once it's the default app for them), with Open With, or by dropping them on the Dock icon. The app is signed ad hoc, not with an Apple Developer ID, so the first time it's opened macOS asks you to allow it in System Settings → Privacy & Security.

### Command-line options

| Option | Purpose |
| --- | --- |
| `<file>…` | Documents to open, each in its own tab |
| `--view <live\|source\|reading>` | View to start in (`markdown` also means source) |
| `--dark` | Start with the dark theme |
| `--find <text>` | Start with the find bar open, searching for the text |
| `--screenshot <file.png>` | Render the window to a PNG without taking focus, then quit |
| `--export-pdf <file.pdf>` | Export the document to a PDF, then quit |

The screenshot and export options are used for testing. They don't change the recent documents list. The images in [`shots/`](shots/) were made with them.

### Tests

```sh
cargo test
```

Unit tests cover each module. The tests in `app_tests.rs` drive the whole app without a window: real key presses in, document text out. One of them types at random and checks that nothing crashes; `MDW_FUZZ=60 cargo test random` makes it run longer.

To time opening, redrawing and typing in documents of several sizes:

```sh
cargo test --release bench -- --ignored --nocapture
```

## Keyboard shortcuts

`Cmd` on macOS, `Ctrl` on Windows and Linux.

| Shortcut | Action |
| --- | --- |
| Cmd+N / Cmd+O | New tab / Open |
| Cmd+W | Close tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab (also Ctrl+PageDown / Ctrl+PageUp) |
| Cmd+S / Cmd+Shift+S | Save / Save As |
| Cmd+Z / Cmd+Y (or Cmd+Shift+Z) | Undo / Redo |
| Cmd+F / Cmd+H | Find / Find and replace (Cmd+Option+F on macOS, where Cmd+H hides the app) |
| Enter / Shift+Enter, F3 / Shift+F3 | Next / previous match |
| Esc | Close the find bar |
| Cmd+P | Export as PDF |
| Cmd+B / Cmd+I | Bold / Italic |
| Cmd+Shift+X | Strikethrough |
| Cmd+E | Inline code |
| Cmd+K | Insert or edit a link |
| Cmd+1 … Cmd+4 | Heading 1–4 |
| Cmd+0 | Normal text |
| Cmd+Shift+8 | Bulleted list |
| Cmd+Shift+7 | Numbered list |
| Cmd+/ | Switch view (Visual → Markdown → Reading) |
| Tab / Shift+Tab | Nest or un-nest a list item, or move between table cells |

On macOS the menus are in the menu bar at the top of the screen, as in other Mac apps, and follow Mac conventions:

| Shortcut | Action |
| --- | --- |
| Cmd+G / Cmd+Shift+G | Find next / previous |
| Cmd+Shift+] / Cmd+Shift+[ | Next / previous tab |
| Cmd+= / Cmd+- | Bigger / smaller text |
| Cmd+Q, Cmd+M, Ctrl+Cmd+F | Quit, minimise, full screen |

## Project layout

| File | What it does |
| --- | --- |
| [`src/main.rs`](src/main.rs) | Reads the command-line options and sets up the window |
| [`src/app.rs`](src/app.rs) | The application: in-window menus (Windows and Linux), toolbar, tabs, find bar, outline, status bar, editor page, dialogs, file handling, shortcuts |
| [`src/markdown.rs`](src/markdown.rs) | A small, forgiving Markdown parser: classifies lines and inline spans, builds the outline and word counts, and exports HTML |
| [`src/style.rs`](src/style.rs) | Turns Markdown into styled egui text and the shapes drawn around it (bullets, check boxes, quote bars, table grids, pictures). The screen and the PDF use the same layout. |
| [`src/table.rs`](src/table.rs) | Column widths, wrapped cells and row heights of tables |
| [`src/page.rs`](src/page.rs) | Remembers the lines, outline, layout and search matches of a document until its text changes |
| [`src/textfile.rs`](src/textfile.rs) | Reads and writes text files: line endings and older encodings |
| [`src/edit.rs`](src/edit.rs) | Text editing operations: wrap and unwrap formatting, block changes, list and table behaviour, Backspace and Delete that understand hidden symbols |
| [`src/macmenu.rs`](src/macmenu.rs) | The native macOS menu bar (built with `muda`) |
| [`src/macopen.rs`](src/macopen.rs) | Receives documents opened from Finder on macOS |
| [`src/find.rs`](src/find.rs) | Finding and replacing text, with match-case and whole-word options |
| [`src/history.rs`](src/history.rs) | Undo and redo: records each change and groups typing into words |
| [`src/pdf.rs`](src/pdf.rs) | A minimal PDF writer with font embedding, image embedding and compression |
| [`src/fonts.rs`](src/fonts.rs) | Finds and loads system fonts for real bold and italic text |
| [`src/recent.rs`](src/recent.rs) | Saves and loads the recent documents list |
| [`build.rs`](build.rs) | On Windows, builds the icon and version details into the .exe |
| [`assets/`](assets/) | The app icon (`icon.ico`, `icon.png`) and `make_icon.py`, which draws it (needs Pillow) |
| [`installer/`](installer/) | The Windows installer: Inno Setup script and build script |

The recent documents list is stored in `recent.txt` in the platform's settings folder:

- macOS: `~/Library/Application Support/Markdown Writer/`
- Windows: `%APPDATA%\Markdown Writer\`
- Linux: `$XDG_CONFIG_HOME/markdown-writer/`

Set `MDW_CONFIG_DIR` to use a different folder.

## Dependencies

- `eframe` 0.37: GUI
- `rfd`: native file dialogs
- `image`: PNG, JPEG and GIF loading, and saving screenshots
- `ttf-parser`: reading font glyphs for PDF embedding
- `miniz_oxide`: compressing PDF streams
- `winit` (macOS only): turns off winit's default menu, and opens the screenshot window without taking focus
- `muda` (macOS only): the native menu bar
- `arboard` (macOS only): reads the clipboard for the Edit menu's Paste
- `objc2`, `objc2-foundation`, `block2` (macOS only): receive documents opened from Finder
- `winresource` (Windows build only): adds the icon to the .exe, using the Windows SDK's resource compiler

## License

Released under the [MIT License](LICENSE).
