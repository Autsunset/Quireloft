# Supported file formats

**English** · **[简体中文 →](formats.zh-CN.md)**

Quireloft **v0.1.45 explicitly recognizes 97 file extensions**. The count includes aliases and template variants, with each extension counted once. Files of different types can share side-by-side, stacked, or nested panes.

| Family | Extensions | What you can do |
| --- | --- | --- |
| Fixed-layout documents and ebooks | `.pdf` `.ofd` `.xps` `.oxps` `.epub` | Read documents; search EPUB and PDF text, and merge, split, print, or export PDFs |
| Word and WPS Writer | `.docx` `.docm` `.dotx` `.dotm` `.doc` `.dot` `.rtf` `.wps` `.wpt` | Read, search, and edit text and basic formatting; save documents imported through conversion as DOCX |
| Workbooks | `.xlsx` `.xlsm` `.xltx` `.xltm` `.xlam` `.xls` `.xlt` `.xla` `.xlsb` `.ods` `.ots` `.et` `.ett` | Browse and search sheets, select ranges, copy, and edit cells; save workbooks imported through conversion as XLSX |
| Delimited text | `.csv` `.tsv` `.tab` | Grid selection, copy and cell editing. Ctrl+F / Ctrl+H opens source search or replace within the current section. Source view supports text commands. |
| PowerPoint and WPS Presentation | `.pptx` `.pptm` `.potx` `.potm` `.ppsx` `.ppsm` `.ppt` `.pot` `.pps` `.dps` `.dpt` | Search text and present full screen. PPTX and related OOXML formats support slide backgrounds and editing existing text. Legacy binary presentations use a text view. |
| OpenDocument | `.odt` `.ott` `.odm` `.odp` `.otp` `.odg` `.otg` `.odf` `.fodt` `.fodp` `.fodg` `.fods` | Read supported content; `.ods` and `.ots` are listed under editable workbooks |
| Visio | `.vsdx` `.vsdm` `.vstx` `.vstm` | Preview supported shapes and text |
| Apple iWork | `.pages` `.numbers` `.key` | View an embedded PDF or preview image |
| 2D CAD | `.dwg` `.dxf` | View, pan, and zoom drawings |
| Common images | `.png` `.jpg` `.jpeg` `.jpe` `.jfif` `.gif` `.webp` `.bmp` `.ico` | Preview, zoom, and print |
| TIFF and scientific images | `.tif` `.tiff` `.btf` `.tf2` `.tf8` | View TIFF, BigTIFF, and OME-TIFF; overlay channels, read raw intensities, measure calibrated rectangles, and export ImageJ ROIs |
| HTML | `.html` `.htm` `.xhtml` `.shtml` | Static reading view, outline, source editing and live split preview. Preview supports up to 2 MiB of source |
| Markdown | `.md` `.markdown` `.mdown` `.mkd` `.mkdn` | Edit source, read, or preview live in a split view |
| LaTeX | `.tex` `.ltx` `.sty` `.cls` `.dtx` | Edit source and preview supported equations |
| JSON | `.json` `.geojson` `.webmanifest` `.code-workspace` | Edit source and jump to it from the outline |
| Vector graphics and diagrams | `.svg` `.mmd` `.mermaid` | Edit source, view rendered graphics, or preview live in a split view |

`.ome.tif` and `.ome.tiff` are handled as `.tif` and `.tiff`. Plain text (`.txt`) and many common source files can also be opened and edited through the general text editor; those extensions are outside the 97. Preview and layout fidelity depend on the features used in the file.

The list follows the native [file dispatch](../native/src/main.rs) and [text preview detection](../native/src/text_document.rs).

[Back to the project README](../README.md)
