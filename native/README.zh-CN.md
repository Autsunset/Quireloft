# 页间原生桌面版

**[English →](README.md)** · **简体中文** · [项目首页](../README.zh-CN.md)

Windows x64 和 Linux x64 共用 Rust 桌面程序。窗口、输入和控件使用 [CPUI](https://github.com/DEEIX-AI/cpui)，界面由 CPU 绘制。Windows 可执行文件可直接启动，无需 WebView2。

CPUI 的源码修订锁定在 [Cargo.toml](Cargo.toml)。桌面程序通过 Cargo 路径依赖直接调用 [PDF](../pdf)、[Office](../office)、[CAD](../cad)、[TIFF](../raster) 和[文本](../text)引擎；文档解析和渲染都在本机完成。

## 本地构建

Windows 构建需要 MSVC C++ 构建工具和 Windows SDK。Ubuntu 构建需要 `libfontconfig1-dev`。

在源码目录根部运行以下命令。

```sh
cargo test --manifest-path native/Cargo.toml --locked
cargo build --manifest-path native/Cargo.toml --release --locked
```

程序位于 `native/target/release/`。Windows 运行 `quireloft.exe`，Linux 运行 `quireloft`。可在命令末尾传入自己的文件路径。直接保存会写回原件，试用时可以先打开副本。

Linux 的文件选择器调用 `zenity` 或 `kdialog`，系统打印调用 CUPS 的 `lp`。

发行版默认在后台下载更新，正常退出后安装。可在「设置 → 关于 → 更新」关闭自动更新、手动更新或更改下载来源。自动模式优先尝试响应最快的来源，也可以直连 GitHub、指定内置镜像，或填写能接收完整 GitHub 下载地址的 HTTPS 镜像前缀。版本与校验信息始终来自 GitHub。Linux 需要系统的 `curl`，安装目录或便携目录需要当前用户可写。[Quireloft Releases](https://github.com/Autsunset/Quireloft/releases)

## 发行包

打包脚本使用 Python 3.11 或更新版本。Windows 安装包需要 NSIS 的 `makensis`，Linux 包使用 `readelf` 检查所需的 glibc 版本。

```sh
python scripts/package-windows.py --platform windows
python3 scripts/package-windows.py --platform linux --max-glibc 2.39
```

在对应平台构建后运行该平台的打包命令。Linux 命令适用于 Ubuntu 24.04 发行构建。输出位于 `交付/原生/`，包含便携包、原生源码包和 SHA-256 清单。Windows 另生成安装程序。

安装程序支持 `/S /ACCEPTLICENSE=1` 静默安装。可用 `/STARTMENU=1`、`/DESKTOP=1` 和 `/ASSOCIATE=1` 启用开始菜单快捷方式、桌面快捷方式和文件关联，传 `0` 关闭对应选项。升级时省略参数会沿用当前安装的选择。安装程序检测到正在使用的旧版本时会中止，关闭应用后可重试。

发布新版时先更新 `native/Cargo.toml` 和 `native/Cargo.lock`，然后推送同版本的 `v<版本号>` 标签。GitHub Actions 会在两端完成测试和打包后发布 Release。`*-app` 或 `*-app.exe` 用于升级已有便携版，新用户下载相应便携包或安装程序。
