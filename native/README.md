# Quireloft native desktop app

**English** · **[简体中文 →](README.zh-CN.md)** · [Project README](../README.md)

Windows x64 and Linux x64 share the same Rust desktop app. The window, input, and controls use [CPUI](https://github.com/DEEIX-AI/cpui), which draws the interface on the CPU. The Windows executable runs without WebView2.

The CPUI revision is pinned in [Cargo.toml](Cargo.toml). The desktop app calls the [PDF](../pdf), [Office](../office), [CAD](../cad), [TIFF](../raster), and [text](../text) engines directly through Cargo path dependencies. It parses and renders documents locally.

## Local builds

On Windows, install the MSVC C++ build tools and Windows SDK. On Ubuntu, install `libfontconfig1-dev`. Run these commands from the repository root:

```sh
cargo test --manifest-path native/Cargo.toml --locked
cargo build --manifest-path native/Cargo.toml --release --locked
```

The executable is in `native/target/release/`: `quireloft.exe` on Windows and `quireloft` on Linux. Pass the path to your own document as an argument to open it. Saving writes back to the original file; work on a copy if you are trying out the editor.

On Linux, the file picker uses `zenity` or `kdialog`, and printing uses the CUPS `lp` command. Release builds download updates automatically and install them when you quit. In **Settings → About → Updates**, you can switch off automatic updates, update manually, or choose a download source. Automatic source selection tries the quickest responding source first. You can also use GitHub directly, choose a listed mirror, or enter an HTTPS mirror prefix that accepts the full GitHub download URL. Quireloft always gets version and checksum information from GitHub. The installation directory must be writable; Linux also needs `curl`.

## Release packages

Packaging requires Python 3.11 or later. The Windows installer uses NSIS `makensis`; the Linux packager uses `readelf` to check the required glibc version.

```sh
python scripts/package-windows.py --platform windows
python3 scripts/package-windows.py --platform linux --max-glibc 2.39
```

Run the packaging command on the corresponding platform after building. The Linux command targets Ubuntu 24.04 release builds. Output goes to `交付/原生/`, including the portable package, native source archive, and SHA-256 checksums. Windows also gets an installer.

Use `/S /ACCEPTLICENSE=1` for a silent Windows install. Set `/STARTMENU=1`, `/DESKTOP=1`, or `/ASSOCIATE=1` to enable Start menu shortcuts, desktop shortcuts, or file associations. Pass `0` to disable an option. Upgrades retain previous choices if you omit the flags. Close Quireloft before running an upgrade.

To release a new version, update `native/Cargo.toml` and `native/Cargo.lock`, then push the matching `v<version>` tag. GitHub Actions tests and packages the release on both platforms. The `*-app` and `*-app.exe` files update an existing portable install. For a fresh install, use a portable package or the Windows installer from [Quireloft Releases](https://github.com/Autsunset/Quireloft/releases).
