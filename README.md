# Rust LaTeX Studio

A native Windows desktop app for LaTeX. Paste LaTeX on the left, read the typeset
PDF on the right.

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-blue)
![Rust](https://img.shields.io/badge/rust-100%25-orange)
![License](https://img.shields.io/badge/license-MIT-green)

## Overview

Rust LaTeX Studio is a small and fast editor for LaTeX. It is one Rust binary
(about 4 MB) with a native window. Type or paste a document, press
`Ctrl+Enter`, and the PDF appears in the same window.

Tectonic does the typesetting as a small helper process. Pdfium draws the PDF
pages with the same engine that Chromium uses.

## Highlights

- **100% pure Rust GUI and backend.** The window, the editor, the PDF view and
  the build logic are all Rust (`eframe`/`egui`, `pdfium-render`). There is no
  JavaScript, no Electron, no browser engine and no runtime to install.
- **No bloat.** The app is a single executable of about 4 MB. The full install,
  with the LaTeX engine, is about 61 MB.
- **Offline-ready caching.** Tectonic keeps the packages it downloads. Later
  runs work without a network connection. A cache miss is detected
  automatically and retried once with the bundle server.
- **Fast warm builds.** Auxiliary files and the package cache are kept between
  compiles, so a second build of the same document takes about 0.5 s.
- **Overleaf and pdfLaTeX compatibility.** A small preamble shim makes common
  Overleaf templates compile under XeTeX, including `\pdfgentounicode`,
  `\DisableLigatures`, `inputenc` and `microtype` lines.
- **Instant preview and export.** Every page is rendered at 150 DPI with zoom
  from 50% to 200%. One click writes the PDF to disk.
- **Live preview.** The **⚡ Auto** switch compiles 1 second after you stop
  typing.
- **Dark and light themes.**

## Option 1: Quick Install (Windows)

1. Open the [Releases page](../../releases/latest).
2. Download **`Rust-LaTeX-Studio-v1.0.0-Setup.exe`** and run it.
   The installer adds Start Menu shortcuts, an optional desktop shortcut and an
   uninstaller. It installs to `C:\Program Files\Rust LaTeX Studio`.
3. Or download **`Rust-LaTeX-Studio-v1.0.0-Windows-x64-Portable.zip`** and
   extract it anywhere, then run `rust-converter-app.exe`. Nothing is written to
   the registry.

Windows 10 or 11 on x64 is required. There is no other dependency. The installer
already contains the LaTeX engine (`bin\tectonic.exe`) and the PDF library
(`pdfium.dll`).

> The first compile downloads the LaTeX package bundle (about 30 MB) and can
> take a few seconds. Later compiles use the local cache.

## Option 2: Build from Source

### Prerequisites

- [Rust and Cargo](https://rustup.rs/) with the `stable-x86_64-pc-windows-msvc`
  toolchain.
- **MSVC Build Tools** with the "Desktop development with C++" workload
  (Visual Studio Build Tools or Visual Studio).
- Two runtime files that are not in the repository:
  - `pdfium.dll` in the repository root, from the
    [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases)
    release `pdfium-win-x64.tgz`.
  - `bin/tectonic.exe`, from the
    [Tectonic releases](https://github.com/tectonic-typesetting/tectonic/releases)
    archive `tectonic-0.17.0-x86_64-pc-windows-msvc.zip`.

The app looks for these files next to the executable, two folders above it (this
covers `cargo run`), and in the current folder.

### Run

```bash
cargo run --release
```

The first build takes a few minutes.

### Make the release folder

```bash
cargo build --release
mkdir -p dist/bin
cp target/release/rust-converter-app.exe dist/
cp pdfium.dll dist/
cp bin/tectonic.exe dist/bin/
```

### Rebuild the installer

Install [Inno Setup 6](https://jrsoftware.org/isinfo.php), then run:

```bash
winget install --id JRSoftware.InnoSetup -e
"/c/Users/$USER/AppData/Local/Programs/Inno Setup 6/ISCC.exe" installer.iss
```

The installer is written to `installer/Rust-LaTeX-Studio-v1.0.0-Setup.exe`.
`installer.iss` packages every file in `dist/`, so make the release folder first.

For the portable archive, zip the contents of `dist/`:

```bash
powershell -NoProfile -Command "Compress-Archive -Path dist/* -DestinationPath installer/Rust-LaTeX-Studio-v1.0.0-Windows-x64-Portable.zip -Force"
```

## How to Use

| Action | How |
| --- | --- |
| Compile | **▶ Compile** button, or `Ctrl+Enter` |
| Save the PDF | **💾 Save PDF** button, or `Ctrl+S` |
| Paste and compile | **📋 Paste & Compile** replaces the editor with the clipboard text, then compiles |
| Auto compile | Turn on **⚡ Auto**; the app compiles 1 s after the last edit |
| Zoom | The **−**, **100%** and **+** buttons. **100%** resets the zoom. Range: 50%–200% |
| Theme | The sun/moon button at the right end of the toolbar |
| Clear | **🗑 Clear** empties the editor and removes `main.aux` and `main.out` |
| Error help | A failed build shows the error lines; open **Full Tectonic log** for the whole log |

### Offline cache and bundle

Open **Tectonic bundle** in the toolbar to change where packages come from. The
value is passed to Tectonic as `-b`. It accepts a URL or a path to a local
`.tar` file. Leave it empty to use the Tectonic default bundle.

The app tries `--only-cached` first. If a package is missing from the cache, it
retries once without that flag, so a new package downloads only when it is
needed. To work fully offline, point the bundle at a local `.tar` file that you
keep on disk.

Working files live in `%TEMP%\rust-latex-studio` (`main.tex`, `main.aux`,
`main.out`, `main.pdf`). A font config file is written to
`%TEMP%\rust-latex-studio-fontconfig\fonts.conf` at startup, so the system fonts
are available to XeTeX.

## Project layout

```
src/main.rs        the whole app: UI, worker thread, Tectonic and pdfium calls
Cargo.toml         crate metadata and the release profile
installer.iss      Inno Setup script for the Windows installer
pdfium.dll         PDF renderer (not tracked)
bin/tectonic.exe   LaTeX engine (not tracked)
dist/              assembled release folder (not tracked)
```

## Roadmap

- **v2: local Rust LLM assistant.** Explain LaTeX errors and suggest a fix, with
  a small model that runs on the local machine and needs no network.
- **Syntax highlighting** in the editor.
- **Multi-file projects**, with `\input` and `\include` support and a file tree.

## License

MIT. See [LICENSE](LICENSE).

Copyright (c) 2026 Ali Tayyab.
