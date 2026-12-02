"""Package a built Windows release and its matching Quireloft sources."""
import hashlib
import json
import os
from pathlib import Path
from shutil import copyfile
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile

root = Path(__file__).resolve().parents[1]
version = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
target = root / "src-tauri/target"
release = target / "x86_64-pc-windows-gnu/release"
if not (release / f"bundle/nsis/Quireloft_{version}_x64-setup.exe").is_file():
    release = target / "release"
delivery = root / "交付"
delivery.mkdir(exist_ok=True)

guide = f"""页间 {version} · Windows x64

解压整个文件夹，运行 quireloft.exe。
点「打开文件」或按 Ctrl+O 选择文件。点「文件栏」查看「文件夹」和「最近打开」。
Ctrl+Shift+O 打开文件夹。点击目录可展开，点击文件即可打开。
拖动标签到文档边缘分屏。鼠标移入窗格标题栏，可用六点手柄移动窗格、放大还原，或收起窗格。
点右下角 LF 可更改换行符，Ctrl+S 写入。点编码可选择「通过编码重新打开」或「通过编码保存」，也可查看原始字节。
齿轮打开可搜索的设置中心，偏好立即生效。
DWG、DXF 图纸以只读模式打开。拖动平移，滚轮缩放，双击或点「适合图纸」回到全图。Ctrl+F 查找图纸文字。
Ctrl+F 查找，Enter 与 Shift+Enter 跳至后一处或前一处，Esc 关闭查找。
现代 Word、Excel 可编辑格式。导入旧文件后可另存为 DOCX 或 XLSX。
按 Ctrl+W 关闭当前文档，鼠标中键单击顶部标签可直接关闭该文档。程序使用系统 WebView2 和内置文档引擎。
软件许可证见 LICENSE.txt。此版本的页间源码与构建脚本随同版本的源码包提供。
"""

with TemporaryDirectory(dir=delivery) as work:
    work = Path(work)
    setup = work / "页间-Windows-x64-安装程序.exe"
    portable = work / "页间-Windows-x64-便携版.zip"
    sources = work / f"页间-{version}-源码.zip"
    copyfile(release / f"bundle/nsis/Quireloft_{version}_x64-setup.exe", setup)
    with ZipFile(portable, "w", ZIP_DEFLATED, compresslevel=7) as z:
        for name in ("quireloft.exe", "WebView2Loader.dll"):
            z.write(release / name, "Quireloft/" + name)
        z.write(root / "LICENSE", "Quireloft/LICENSE.txt")
        z.write(root / "支持格式.md", "Quireloft/支持格式.md")
        z.write(root / "src-tauri/THIRD-PARTY-NOTICES.txt", "Quireloft/THIRD-PARTY-NOTICES.txt")
        z.writestr("Quireloft/使用说明.txt", guide.replace("\n", "\r\n").encode("utf-8-sig"))
        for sample in sorted((root / "验收样本").iterdir()):
            z.write(sample, "Quireloft/验收样本/" + sample.name)
    with ZipFile(sources, "w", ZIP_DEFLATED, compresslevel=7) as z:
        for folder, dirs, files in os.walk(root):
            dirs[:] = sorted(d for d in dirs if d not in {"target", "dist", "node_modules", "gen", "交付", ".git", "__pycache__"})
            for name in sorted(files):
                file = Path(folder) / name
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
