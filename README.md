# Quireloft · 页间

[![Read in Simplified Chinese](docs/assets/zh-cn.svg)](README.zh-CN.md)

Quireloft is a native desktop workspace for reading, comparing, and lightly editing local files. When you just need to check a PDF, fix a few spreadsheet cells, or edit a few lines of code, you can do it in one window without switching among WPS, Office, and VS Code. The desktop app and its document engines are written in **Rust**, with a native interface built on **CPUI**. Files are parsed and rendered on your computer.

**[Download for Windows or Linux](https://github.com/Autsunset/Quireloft/releases)** · [Supported formats](docs/formats.md) · [Build and release guide](native/README.md)

[![Quireloft workspace with an XLSX workbook, a PDF, a Word document, and an SVG open in four panes](docs/screenshots/mixed-workspace.png)](docs/screenshots/mixed-workspace.png)

*An XLSX workbook, a PDF, a DOCX document, and an SVG in one window. Click any screenshot to open the full-size PNG.*

## What you can do

- **Compare files in any layout.** Drag a tab to any pane edge for a side-by-side or stacked view. Split a pane again to mix both directions. A PDF and a Word document are one example; you can combine any supported file types.
- **Read and make quick edits.** Search, merge, split, or print PDFs. Edit text and basic formatting in Word documents, select and edit ranges in Excel or CSV, and work with plain text and source code.
- **Preview as you write.** Markdown, LaTeX, SVG, and Mermaid have source, preview, and live split views. Jump from the JSON outline to the matching location in the source.
- **Inspect drawings and scientific images.** Pan and zoom through 2D DWG and DXF drawings. In TIFF and OME-TIFF, switch channels, Z slices, and time points, overlay channels, read raw intensities, measure calibrated rectangles, and export ImageJ ROIs.

**Version 0.1.43 explicitly recognizes 93 file extensions**, including aliases such as `.jpg` and `.jpeg`. It also opens plain text and many source files. Preview, editing, and save options vary by format; see the [full list](docs/formats.md).

## Technology stack

The Windows and Linux app shares one Rust codebase. [CPUI](https://github.com/DEEIX-AI/cpui) is the native desktop framework behind the window and controls, and it draws the interface on the CPU. The app calls its Rust document engines directly. Windows HTML previews use the system WebView2 Runtime; other document formats do not require it.

| Component | Libraries and responsibilities |
| --- | --- |
| [Desktop](native/Cargo.toml) | `cpui` for the interface and input; `syntect` for syntax highlighting |
| [PDF](pdf/Cargo.toml) | `hayro` for rendering; `lopdf` for PDF structure and page operations |
| [Office](office/Cargo.toml) | `calamine` for importing workbooks such as XLS, XLSB, and ODS; `quick-xml` for worksheet XML |
| [CAD](cad/Cargo.toml) and [scientific images](raster/Cargo.toml) | `acadrust` for DWG and DXF; `tiff` for TIFF decoding |
| [Text](text/Cargo.toml) and [previews](native/Cargo.toml) | `quireloft-text` for chunked text; `pulldown-cmark`, `latex-rust`, `resvg`, and `mermaid-rs-renderer` for markup and graphics |

## Performance and footprint

Quireloft renders PDF pages near the viewport, loads worksheets on demand, evicts sheet data over its cache budget, and reads large text files in chunks. Search and saves can run in the background.

The code editor updates the line index and syntax highlighting incrementally. Hidden tabs can release large caches without losing edits or undo history. Live Markdown previews keep the whole document in one continuous scroll view, group rapid edits, and prepare formulas and Mermaid diagrams for the visible region while reusing unchanged assets.

In one v0.1.29 test on Windows 11 x64 (Core i7-12800HX, 24 logical processors), a PDF, DOCX, XLSX, and SVG stayed visible in four panes for about 15 seconds after loading. The process used **about 84 MiB of private working set** (median) and **less than 0.01% average CPU** across all logical processors while idle. Files in the Windows installation directory totaled **about 70 MiB**. Resource use varies with the files and what you do with them.

## More screenshots

| Live Markdown preview | DWG construction drawing |
| --- | --- |
| [![Markdown source beside a live preview with a table, Mermaid diagram, and LaTeX equations](docs/screenshots/markdown-live-preview.png)](docs/screenshots/markdown-live-preview.png) | [![Detail of a DWG construction drawing, with wiring routes, device positions, and annotations](docs/screenshots/cad-construction-detail.png)](docs/screenshots/cad-construction-detail.png) |
| Edit the source while checking the layout, diagrams, and equations. | Zoom in on wiring routes, equipment, and annotations. |

## Installation and build

The [Releases page](https://github.com/Autsunset/Quireloft/releases) has an installer and a portable package for Windows x64, and a portable package for Linux x64. Quireloft checks for updates in the background.

Run from the repository root. You can pass a file path after `--` to open it at startup.

```sh
cargo run --manifest-path native/Cargo.toml --release --locked
```

Use `cargo build --manifest-path native/Cargo.toml --release --locked` to build on Windows or Linux x64. The executable is in `native/target/release/`: `quireloft.exe` on Windows and `quireloft` on Linux. Linux uses `zenity` or `kdialog` for file dialogs and the CUPS `lp` command for printing.

On Windows you can choose Start menu and desktop shortcuts, and whether to add Quireloft to **Open with**. Your default apps stay in place. The installer removes detected older versions while keeping documents, drafts, and workspaces. On Linux, run `python3 install-desktop.py` in the extracted portable directory to register a desktop entry, or add `--uninstall` to remove it. Files opened from the system or command line go to the running window if there is one.

## Usage notes

### Workspace

Use the sidebar buttons to open files or add folders. Folders can be expanded, collapsed, and filtered by name. Reopen up to 30 recent items, or add a folder by dropping it into the window or pressing **Ctrl+Shift+O**. Quireloft remembers folder groups, open tabs, splits, and drafts.

Drag a tab along the tab bar to reorder it, to an edge to split the pane, or to the center to place it in that pane. Resize panes by dragging their dividers. Middle-click a tab to close it; Quireloft prompts if there are unsaved changes. The status bar lets you pick a built-in app icon or import a PNG or ICO.

**Ctrl+Shift+S** saves an editable file to a new path. Quireloft saves Word documents and workbooks imported through conversion as `.docx` or `.xlsx`. Regular saves write to the original file. Drafts are saved in the background and can be restored after an unexpected exit.

### Spreadsheets and text

Drag to select a rectangular range. Use **Ctrl+C** to copy it, **Ctrl+V** to paste from the top left, **Delete** to clear it, and **Ctrl+Z / Ctrl+Y** to undo or redo. **Ctrl+F** searches the current sheet. CSV, TSV, and TAB can switch between grid and source views, and cell edits preserve quoting and line breaks in untouched fields.

Text files support syntax highlighting for common source languages. **Ctrl+F** searches as you type, **Ctrl+H** (**⌘⌥F** on macOS) opens replacement, and **F3 / Shift+F3** move between matches. In the find field, **Enter / Shift+Enter** move forward or backward. **Ctrl+F3 / Ctrl+Shift+F3** search for the selected text or the word at the caret (use ⌘ in place of Ctrl on macOS). Search supports case sensitivity, whole words, and regular expressions. Quireloft can detect UTF-8, UTF-16 with a BOM, and GB18030; it offers 22 encodings and lets you choose LF, CRLF, or CR line endings. Supported UTF-8 and UTF-16 files over 2 MiB can be edited in chunks. Start a new Markdown or text document with **Ctrl+N**.

Markdown provides a rendered reading view and a **write-as-you-preview** split view. The reading view automatically opens a persistent outline sidebar when the document has headings. Use **Outline** to show or hide it, drag its divider to resize it, and click a heading to jump without closing the outline. Markdown also keeps the source editor and live preview synchronized while you type.

HTML, HTM, XHTML, and SHTML files offer source, browser preview, and live split views. On Windows, the preview uses the system's WebView2 browser engine, preserving HTML structure, scripts, styles, and relative resources. External links open in the system browser; a WebView2 Runtime is required.

Press **F1** or **Ctrl+Shift+P** in the text editor to search text commands. Move and copy lines, remove blank or duplicate lines, sort, change case, convert indentation (four spaces per tab), and format or minify JSON. Cleanup and sorting apply to selected lines or the whole document. In chunked files they apply to complete lines of the current section. **Settings → Keyboard shortcuts** lists each command and lets you search by name or key.

### Word, PDF, and other documents

Use **Edit text** or right-click a paragraph in Word. Character formatting and paragraph alignment can be saved back to DOCX, including edits to headers and footers. Word, PowerPoint, and EPUB support full-text search.

In PPTX files, preview slide backgrounds and edit existing text with **Edit slide text**. Press `F5` to present from the beginning, `Shift+F5` to start from the current slide, and `Esc` to exit.

PDF supports continuous scrolling, zoom, page jumps, and text layer search. Merge unencrypted PDFs, rearrange pages, split a document, or export page images. Print layouts include multiple pages per sheet, booklets, and watermarks. Quireloft can also open PDFs or preview images embedded in Apple Pages, Numbers, and Keynote files.

## Community links

[CPUI](https://github.com/DEEIX-AI/cpui) · [Rust](https://www.rust-lang.org/) · [LINUX DO](https://linux.do/)

[Build and release guide](native/README.md) · [License](LICENSE)
