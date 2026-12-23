# 支持的文件格式

**[English →](formats.md)** · **简体中文**

页间原生版 **v0.1.44 明确识别 97 个文件扩展名**。数字按扩展名去重，包含同一格式的别名和模板变体。不同格式可以在同一工作区左右、上下或混合分屏。

| 类型 | 扩展名 | 在页间中可做什么 |
| --- | --- | --- |
| 版式文档与电子书 | `.pdf` `.ofd` `.xps` `.oxps` `.epub` | 阅读；PDF 支持文字层查找、合并、拆分、打印和导出，EPUB 支持全文查找 |
| Word 与 WPS 文字 | `.docx` `.docm` `.dotx` `.dotm` `.doc` `.dot` `.rtf` `.wps` `.wpt` | 阅读、查找、编辑文字和基础格式；以转换方式导入的文件保存为 DOCX |
| 工作簿 | `.xlsx` `.xlsm` `.xltx` `.xltm` `.xlam` `.xls` `.xlt` `.xla` `.xlsb` `.ods` `.ots` `.et` `.ett` | 浏览工作表、查找、框选复制和编辑单元格；以转换方式导入的工作簿保存为 XLSX |
| 分隔符表格 | `.csv` `.tsv` `.tab` | 表格视图支持框选、复制和编辑。Ctrl+F / Ctrl+H 打开源码查找或替换，分块文件搜索当前块。源码支持文本命令 |
| PowerPoint 与 WPS 演示 | `.pptx` `.pptm` `.potx` `.potm` `.ppsx` `.ppsm` `.ppt` `.pot` `.pps` `.dps` `.dpt` | 查找文字、全屏放映。PPTX 等 OOXML 格式支持背景预览和修改已有文字。旧版二进制演示文稿以文字形式显示。 |
| OpenDocument 文档 | `.odt` `.ott` `.odm` `.odp` `.otp` `.odg` `.otg` `.odf` `.fodt` `.fodp` `.fodg` `.fods` | 阅读支持的内容；`.ods` 和 `.ots` 归入可编辑的工作簿 |
| Visio | `.vsdx` `.vsdm` `.vstx` `.vstm` | 预览支持的图形与文字 |
| Apple iWork | `.pages` `.numbers` `.key` | 查看文件内嵌的 PDF 或预览图 |
| 二维 CAD | `.dwg` `.dxf` | 查看图纸，平移和缩放 |
| 常见图片 | `.png` `.jpg` `.jpeg` `.jpe` `.jfif` `.gif` `.webp` `.bmp` `.ico` | 预览、缩放、打印 |
| TIFF 与科研影像 | `.tif` `.tiff` `.btf` `.tf2` `.tf8` | 预览 TIFF、BigTIFF、OME-TIFF；支持通道叠加、灰度查看、带标定的矩形测量和 ImageJ ROI 导出 |
| HTML | `.html` `.htm` `.xhtml` `.shtml` | 静态阅读、标题目录、源码编辑和实时分栏预览。预览支持最多 2 MiB 的源码 |
| Markdown | `.md` `.markdown` `.mdown` `.mkd` `.mkdn` | 编辑源码、阅读或实时分栏预览 |
| LaTeX | `.tex` `.ltx` `.sty` `.cls` `.dtx` | 编辑源码、阅读支持的公式或实时分栏预览 |
| JSON | `.json` `.geojson` `.webmanifest` `.code-workspace` | 编辑源码，并从结构树定位到对应位置 |
| 矢量图与图表 | `.svg` `.mmd` `.mermaid` | 编辑源码、查看图形或实时分栏预览 |

`.ome.tif` 和 `.ome.tiff` 按各自的最后一个扩展名识别，未重复计数。`.txt` 以及许多常见源码文件可以通过通用文本编辑器打开和修改，也未计入 97 个扩展名。能否预览特定内容或保留排版取决于原文件使用的功能。

扩展名清单依据原生版的[文件分派](../native/src/main.rs)和[文本预览识别](../native/src/text_document.rs)整理。

[返回项目首页](../README.zh-CN.md)
