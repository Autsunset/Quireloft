# Quireloft · 页间

页间是一款本地文档阅读和编辑器。可在同一窗口分屏查看 PDF、Office 文档、代码、图片和 CAD 图纸。文档解析在本机完成。

Quireloft is a local document reader and editor. Open documents side by side, search their contents, and edit text, Word files and spreadsheets in one workspace.

## 开发

安装 Node.js 22.12 或更高版本后，在项目根目录执行 `npm ci` 和 `npm run dev` 启动浏览器版。桌面版使用 Rust 和 Tauri，执行 `npm run desktop -- dev` 启动。构建前端执行 `npm run build`，运行回归测试执行 `npm test` 和 `npm run test:browser`。

[支持的格式](支持格式.md) · [开发与构建说明](开发文档.md) · [许可证](LICENSE)
