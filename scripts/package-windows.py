"""Package a built Windows release and its matching Quireloft sources."""
import hashlib
import json
import os
import subprocess
from pathlib import Path
from shutil import copyfile
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile

root = Path(__file__).resolve().parents[1]
config = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
product, version = config["productName"], config["version"]
release_name = f"{product}-{version}"
bundled_setup = f"bundle/nsis/{product}_{version}_x64-setup.exe"
target = root / "src-tauri/target"
release = target / "x86_64-pc-windows-gnu/release"
if not (release / bundled_setup).is_file():
    release = target / "release"
delivery = root / "交付"
delivery.mkdir(exist_ok=True)

guide = f"""页间 {version} · Windows x64

解压整个文件夹，运行 quireloft.exe。
点「打开文件」或按 Ctrl+O 选择文件。点「文件栏」查看「文件夹」和「最近打开」。
Ctrl+Shift+O 打开文件夹。点击目录可展开，点击文件即可打开。
拖动标签到文档边缘分屏。鼠标移入窗格标题栏，可用六点手柄移动窗格、放大还原，或收起窗格。
点右下角 LF 可更改换行符，Ctrl+S 写入。点编码可选择「通过编码重新打开」或「通过编码保存」，也可查看原始字节。
安装程序和应用首次启动会匹配系统界面语言。可在「设置 → 通用 → 界面语言」选择跟随系统、简体中文、繁體中文或 English。
DWG、DXF 图纸以只读模式打开。拖动平移，滚轮缩放，双击或点「适合图纸」回到全图。Ctrl+F 查找图纸文字。
科研 TIFF 支持 C/Z/T、原始灰度和矩形 ROI。调整显示上下限或 Ctrl 加滚轮缩放；另存为保留原文件全部字节，选区可单独导出为 ImageJ ROI。
Ctrl+F 查找，Enter 与 Shift+Enter 跳至后一处或前一处，Esc 关闭查找。
现代 Word、Excel 可编辑格式。导入旧文件后可另存为 DOCX 或 XLSX。
按 Ctrl+W 关闭当前文档，鼠标中键单击顶部标签可直接关闭该文档。程序使用系统 WebView2 和内置文档引擎。
软件许可证见 LICENSE.txt。此版本的页间源码与构建脚本随同版本的源码包提供。
"""

english_guide = f"""Quireloft {version} for Windows x64

Extract the entire folder and run quireloft.exe. The installer and first launch use the system display language. Switch languages in Settings > General > Interface language.

Ctrl+O opens files. Ctrl+Shift+O opens a folder in the Files sidebar. Drag a tab to a document edge to split the workspace. Middle-click a tab to close it.
Ctrl+F finds text. Press Enter or Shift+Enter to move between matches. Use Edit to format supported Word documents or Excel workbooks.
Open a TIFF, ImageJ or single-file OME-TIFF stack. Use C/Z/T and display contrast controls, or drag a Rectangle ROI to measure raw values. Save As copies the original bytes. Export ROI writes an ImageJ selection.
See LICENSE.txt and THIRD-PARTY-NOTICES.txt for licensing information.
"""


def source_files():
    if (root / ".git").exists():
        tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=root)
        for path in tracked.split(b"\0"):
            if path:
                yield root / os.fsdecode(path)
    else:
        for folder, dirs, files in os.walk(root):
            dirs[:] = sorted(d for d in dirs if d not in {"target", "dist", "node_modules", "gen", "交付", ".git", "__pycache__"})
            for name in sorted(files):
                if name != ".env" and not name.startswith(".env."):
                    yield Path(folder) / name


with TemporaryDirectory(dir=delivery) as work:
    work = Path(work)
    setup = work / f"{release_name}-windows-x64-setup.exe"
    portable = work / f"{release_name}-windows-x64-portable.zip"
    sources = work / f"{release_name}-source.zip"
    copyfile(release / bundled_setup, setup)
    with ZipFile(portable, "w", ZIP_DEFLATED, compresslevel=7) as z:
        for name in ("quireloft.exe", "WebView2Loader.dll"):
            z.write(release / name, "Quireloft/" + name)
        z.write(root / "LICENSE", "Quireloft/LICENSE.txt")
        z.write(root / "支持格式.md", "Quireloft/支持格式.md")
        z.write(root / "src-tauri/THIRD-PARTY-NOTICES.txt", "Quireloft/THIRD-PARTY-NOTICES.txt")
        z.writestr("Quireloft/使用说明.txt", guide.replace("\n", "\r\n").encode("utf-8-sig"))
        z.writestr("Quireloft/README.txt", english_guide.replace("\n", "\r\n"))
        z.write(root / "tests/windows-memory.ps1", "Quireloft/Measure-QuireloftMemory.ps1")
        for sample in sorted((root / "验收样本").iterdir()):
            z.write(sample, "Quireloft/验收样本/" + sample.name)
    with ZipFile(sources, "w", ZIP_DEFLATED, compresslevel=7) as z:
        for file in source_files():
            z.write(file, f"Quireloft-{version}/" + file.relative_to(root).as_posix())
    for archive in (portable, sources):
        with ZipFile(archive) as z:
            if bad := z.testzip():
                raise ValueError(f"损坏的归档条目 {bad}")
    sums = work / "SHA256SUMS.txt"
    outputs = (setup, portable, sources)
    sums.write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in outputs), encoding="utf-8")
    for file in (*outputs, sums):
        os.replace(file, delivery / file.name)
