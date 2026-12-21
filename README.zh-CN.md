# Quireloft · 页间

[![Read in English](docs/assets/en.svg)](README.md)

页间（Quireloft）是一款用 **Rust** 和 **CPUI** 构建的原生桌面文档工作台。只想查一页 PDF、改几个表格单元格或修几行代码时，可以在同一个窗口完成，少在 WPS、Office 和 VS Code 之间来回切换。文件在本机解析和渲染，无需上传。

**[下载 Windows / Linux 版](https://github.com/Autsunset/Quireloft/releases)** · [完整格式清单](docs/formats.zh-CN.md) · [构建与发布说明](native/README.zh-CN.md)

[![页间四窗格工作区：左上 XLSX、右上 PDF、左下 DOCX、右下 SVG](docs/screenshots/mixed-workspace.png)](docs/screenshots/mixed-workspace.png)

*同一个窗口打开 XLSX、PDF、DOCX 和 SVG。点击截图可查看原始像素。*

## 日常能做什么

- **混合分屏对照。** 任意受支持的文件都可放入同一工作区。把标签拖到窗格左、右、上、下边缘，即可左右或上下分屏；窗格可继续拆分，组合成四窗格等布局。比如把 PDF 和 Word 上下叠放，也可以同时对照表格和图纸。
- **阅读与轻量编辑。** PDF 可连续阅读、搜索文字层、合并、拆分和打印；支持修改 Word 文字与基础格式、框选和编辑 Excel 或 CSV，以及编辑 Markdown、JSON、文本和代码。
- **实时预览。** Markdown、LaTeX、SVG 和 Mermaid 可切换源码、预览或实时分栏。JSON 可从结构树定位到源码。
- **打开工程图与科研图像。** 预览 DWG、DXF 二维图纸，缩放查看线路与标注；在 TIFF / OME-TIFF 中切换 C/Z/T、叠加通道、查看原始灰度、测量有标定的矩形选区并导出 ImageJ ROI。

**v0.1.43 明确识别 93 个文件扩展名**（包含 `.jpg`、`.jpeg` 这类别名），普通文本和源码也可打开。编辑、预览和保存能力因格式而异，见[支持的文件格式](docs/formats.zh-CN.md)。

## 技术栈

Windows 和 Linux 共用 Rust 桌面程序与文档引擎。界面使用 [CPUI](https://github.com/DEEIX-AI/cpui)，一个在 CPU 上绘制界面的 Rust 原生桌面框架。窗格、标签、文件栏和编辑控件由 CPUI 提供绘制与交互基础；桌面程序直接调用各文档引擎。Windows 的 HTML 预览使用系统 WebView2 Runtime，其他文档格式不依赖它。

| 模块 | 主要依赖与用途 |
| --- | --- |
| [原生桌面](native/Cargo.toml) | `cpui` 负责界面与交互，`syntect` 提供源码高亮 |
| [PDF](pdf/Cargo.toml) | `hayro` 渲染页面，`lopdf` 处理 PDF 结构和页面操作 |
| [Office](office/Cargo.toml) | `calamine` 导入 XLS、XLSB 和 ODS 等工作簿，`quick-xml` 处理工作表 XML |
| [CAD](cad/Cargo.toml) · [科研影像](raster/Cargo.toml) | `acadrust` 解析 DWG / DXF，`tiff` 解码 TIFF |
| [文本](text/Cargo.toml) · [预览](native/Cargo.toml) | `quireloft-text` 处理大文本分块；`pulldown-cmark`、`latex-rust`、`resvg`、`mermaid-rs-renderer` 支持标记语言和图形预览 |

## 性能与资源占用

PDF 只绘制视口附近的页面；工作表按需加载，并释放超过缓存预算的数据；大文本分块读取。查找和保存等耗时操作可在后台执行。

源码编辑器增量更新行索引和语法高亮。隐藏标签可释放较大的缓存，保留未保存修改和撤销历史。Markdown 实时预览使用连续滚动，合并连续输入，并按可见区域准备公式和 Mermaid 图表，同时复用未变化的资源。

在 Windows 11 x64（Core i7-12800HX，24 个逻辑处理器）上测试 v0.1.29：四窗格同时显示 PDF、DOCX、XLSX 和 SVG，加载完毕后静置约 15 秒。应用的**私有工作集约 84 MiB**（采样中位数），**平均 CPU 占用低于 0.01%**（按全部逻辑处理器计算）；安装目录的文件合计**约 70 MiB**。打开更大的文件或持续滚动、编辑、导出时，占用会随工作负载变化。

## 更多截图

| Markdown 实时分栏 | DWG 智能控制施工图 |
| --- | --- |
| [![Markdown 左侧为源码，右侧实时预览表格、Mermaid 图表与 LaTeX 公式](docs/screenshots/markdown-live-preview.png)](docs/screenshots/markdown-live-preview.png) | [![DWG 施工图局部，显示布线、设备位置和文字标注](docs/screenshots/cad-construction-detail.png)](docs/screenshots/cad-construction-detail.png) |
| 写作时同时查看排版、图表与公式。 | 放大检查布线、设备位置和施工标注。 |

## 安装与构建

Windows x64 提供安装包和便携包，Linux x64 提供便携包。安装后，页间会在后台检查新版本。[下载与版本记录](https://github.com/Autsunset/Quireloft/releases)

在项目根目录启动原生版。命令末尾也可以传入自己的文件路径。

```sh
cargo run --manifest-path native/Cargo.toml --release --locked
```

在 Windows x64 和 Linux x64 上均可用 `cargo build --manifest-path native/Cargo.toml --release --locked` 构建。程序位于 `native/target/release/`，Windows 文件名是 `quireloft.exe`，Linux 文件名是 `quireloft`。Linux 的文件对话框使用 `zenity` 或 `kdialog`，打印使用 CUPS 的 `lp` 命令。

Windows 安装时可以分别选择开始菜单快捷方式、桌面快捷方式和文件关联。全新安装默认勾选开始菜单快捷方式，升级沿用上次的选择。选择文件关联会将页间添加到系统的「打开方式」，并保留现有默认应用。安装器会在安装前移除检测到的旧原生版和旧 JS 版，并保留文档、草稿和工作区。Linux 便携包可在解压目录运行 `python3 install-desktop.py` 注册桌面入口，运行同一脚本并加上 `--uninstall` 可移除。从系统或命令行再次打开文件时，文件进入已有的页间窗口。

## 使用说明

### 工作区

通过文件栏上方的图标打开文件或添加文件夹。各文件夹独立展开和收起，可按名称筛选或重开最近 30 个项目。按 Ctrl+Shift+O 或拖入文件夹也能添加。正常退出时保存文件夹分组、展开状态及最近记录。

原生版首次启动时会读取旧版的本地工作区，恢复已打开的文件、活动标签、文件栏目录和最近记录。旧版已保存的草稿以独立副本打开，原件及旧版草稿保留在原处。已有原生工作区时沿用该工作区。

顶栏的下拉菜单可切换已打开的标签。沿标签栏拖动可调整顺序，拖到窗格任一边缘可分屏，拖到中央可放入该窗格。分隔线可调整，窗格可放大、移动或收起。中键点击标签可以关闭它，未保存的更改会先提示确认。正常退出时保存标签、分屏和未保存草稿。

状态栏的「应用图标」可以在五款内置图标中切换，也可以导入自己的 PNG 或 ICO。选择保存在本机，按「重启应用」后生效。

可编辑的文档支持「另存为」和 Ctrl+Shift+S。另存会保留原文件，并在成功后让当前标签指向新文件。导入的旧格式 Word 文档和工作簿可编辑后保存为 `.docx` 或 `.xlsx`。其他文档另存时沿用原扩展名。直接保存会写回原文件，试用时可以打开样本的副本。

有未保存修改时，原生版会在后台更新工作区草稿。异常退出后重开会尝试恢复最近一次写入的草稿，原件已变化的草稿可在「待恢复草稿」中导出。

### 工作簿与 CSV

在工作表中，拖动鼠标可选中矩形区域。按住 Shift 点击或按方向键可延伸选区，拖到视口边缘可继续滚动选择。Ctrl+C 复制选区，Ctrl+V 从选区左上角粘贴表格，Delete 清空选区。Ctrl+Z / Ctrl+Y 撤销和重做本次保存前的操作。Ctrl+F 会在后台查找当前工作表，结果可跳转到对应单元格。对选区应用的格式会随保存写入工作簿。

切换工作表时，原生版会在后台加载目标工作表，并释放非当前工作表中超出缓存预算的解析数据。未保存修改和撤销历史随工作簿保留。

原生版可在表格和源码之间切换查看 CSV、TSV 和 TAB。表格支持拖动框选、复制及单元格编辑。大文件按记录分块，跨块的长记录可在源码视图编辑。表格编辑保留其他字段的引号、换行和原文件 BOM。

### 文本、代码与实时预览

原生文本编辑可自动识别 UTF-8、带 BOM 的 UTF-16 和 GB18030。普通文本、Markdown 和分块文本提供 22 种重读及保存编码，并可设置 LF、CRLF 或 CR。超过 2 MiB 的 UTF-8 和带 BOM 的 UTF-16 文本按块编辑。重读只重新解释磁盘字节，保存时逐块转换大文本。按 Ctrl+F 即时查找，按 Ctrl+H（macOS 上为 ⌘⌥F）展开替换，按 F3 / Shift+F3 循环跳转。在查找框中，Enter / Shift+Enter 跳到下一处或上一处。Ctrl+F3 / Ctrl+Shift+F3 按选中文字或光标处的词向后或向前查找（macOS 使用 ⌘ 代替 Ctrl）。查找支持区分大小写、全字匹配与正则表达式。大文本在后台搜索并跳到匹配的文本块。

在正文中按 **F1** 或 **Ctrl+Shift+P** 打开「文本命令」，可移动或复制行、清理空行和重复行、排序、转换大小写和缩进（每级四个空格）。普通 JSON 文件还支持格式化和压缩。清理和排序默认作用于选中行，无选区时处理全文；分块文本处理当前块内的完整行。打开**设置 → 快捷键**，可按命令名或按键搜索。

原生版在后台保存文档，大文本边写入边更新分块索引。保存期间可以切换并编辑其他标签。普通文本和 Markdown 的当前标签也可继续编辑，后续修改会保持为未保存。

点击标签栏右侧的 `+` 或按 Ctrl+N 可开始写未命名文档。首次保存时选择 `.md` 或 `.txt` 文件名。未命名文档也会写入工作区草稿。

Markdown 提供渲染后的阅读视图，以及**边写边预览**的实时分栏视图。阅读视图支持表格、列表、引用与代码块；表格列宽统一、同行单元格高度统一。包含标题时默认展开常驻大纲侧栏，可拖动分隔线调整宽度，点击标题跳转后侧栏保持展开；LaTeX 阅读视图也可使用大纲。HTML、HTM、XHTML 和 SHTML 同样提供源码、浏览器预览和实时分栏；Windows 使用系统 WebView2 浏览器引擎，保留 HTML 结构、脚本、样式和相对资源，外部链接交给系统浏览器打开，需要安装 WebView2 Runtime。

LaTeX 源码可切换到阅读或实时分栏预览。原生版在后台提取章节和正文，并绘制支持的公式。Markdown 阅读视图也支持 `$…$` 和 `$$…$$`。预览使用内置数学字体，未能排版的公式显示原始表达式。

SVG 提供源码、图像和实时分栏视图。预览在后台本地绘制，最长边为 2048 像素，隐藏标签后释放位图。仅加载 SVG 内嵌的受支持位图资源。

Mermaid 的 `.mmd`、`.mermaid` 文件可切换源码、图像和实时分栏，Markdown 的 `mermaid` 代码块也能显示图表。单图预览最多支持 32 KiB 和 400 行。解析失败时保留源码并显示提示。

代码文件打开后可直接编辑，支持等宽字体、行号和语法高亮。HTML 可从文档右上角用默认浏览器打开已保存的文件。

JSON 编辑器可展开「JSON 结构」侧栏。点击对象或数组中的节点可在源码中定位，结构栏保留键的原始顺序、重复键和长整数的原始写法。

### Word、PDF 和其他阅读格式

在 Word 中，点「编辑文字」选择文字段，也可以右键点击段落。可在正文、页眉和页脚之间切换。格式可应用到整段文字或指定字符范围。字体、字号、粗体、斜体、下划线、字色和段落对齐会随保存写回 DOCX。修改和格式可随工作区草稿恢复。

Word 阅读视图按文档纸张和边距显示，保留显式分页，并按内容估算自动分页。表格显示合并单元格、列宽和底色。当前页面按需加载内嵌图片。

在 Word、PPT 和 EPUB 中按 `Ctrl+F` 可查找全文，并跳到匹配位置。Word 查找覆盖正文、表格、页眉和页脚。

打开 PPTX 可预览幻灯片背景，点击「编辑幻灯片文字」可修改已有文本框的内容。按 `F5` 从头放映，`Shift+F5` 从当前页放映，`Esc` 退出。

PDF 可连续滚动、缩放和跳页。原生版按需绘制当前视口附近的页面。Ctrl+F 可查找文档的文字层，按上一处或下一处跳到匹配文字。可用「合并 PDF」添加其他未加密的 PDF，跨文件调整页面顺序并移除不需要的页面。输出保留选入页面的文字和矢量内容，可保存为新的 PDF。

对未加密的 PDF，「PDF 导出」可逐页、按固定页数或按指定范围拆分，也可把指定页面导出为 PNG、JPEG 或合成长图。图片可选彩色、灰度和黑白。批量导出到同一目录，已有同名文件时会提示。

PDF 支持多页拼版、小册子、水印和导出打印版 PDF。PDF 和图片均可通过系统打印。

Pages、Numbers 和 Keynote 文件内嵌的 PDF 可用原生阅读器滚动、查找、打印、合并或导出。只有图片预览的文件可查看预览图。

## 友情链接

[CPUI](https://github.com/DEEIX-AI/cpui) · [Rust](https://www.rust-lang.org/) · [LINUX DO](https://linux.do/)

[构建与发布说明](native/README.zh-CN.md) · [许可证](LICENSE)
