# 页间原生桌面版

Windows x64 和 Linux x64 共用 Rust 与 CPUI 界面及 Rust 文档引擎。Windows 可执行文件可直接启动，无需 WebView2。

在源码目录根部运行以下命令。

```sh
cargo test --manifest-path native/Cargo.toml --locked
cargo build --manifest-path native/Cargo.toml --release --locked
```

程序位于 `native/target/release/`。Windows 运行 `quireloft-native.exe`，Linux 运行 `quireloft-native`。可传入 `验收样本/物资清单.xlsx` 等文件路径来打开文档。保存会写回原文件，验收时使用样本副本。

Linux 的文件选择器调用 `zenity` 或 `kdialog`，系统打印调用 CUPS 的 `lp`。

## 发行包

打包脚本使用 Python 3.11 或更新版本。Windows 安装包需要 NSIS 的 `makensis`，Linux 包使用 `readelf` 检查所需的 glibc 版本。

```sh
python scripts/package-windows.py --platform windows
python3 scripts/package-windows.py --platform linux --max-glibc 2.39
```

在对应平台构建后运行该平台的打包命令。Linux 命令适用于 Ubuntu 24.04 发行构建。输出位于 `交付/原生/`，包含便携包、原生源码包和 SHA-256 清单。Windows 另生成安装程序。
