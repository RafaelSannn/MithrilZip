<p align="center">
  <img src="docs/media/mithrilzip.png" width="76" height="76" alt="MithrilZip logo">
</p>

<h1 align="center">MithrilZip</h1>

<p align="center">
  <strong>Native Rust archive manager with a lock-free Hybrid Engine, deep Windows &amp; Linux integration, and zero telemetry.</strong>
</p>

<p align="center">
  <a href="https://github.com/RafaelSannn/MithrilZip/actions/workflows/ci.yml"><img src="https://github.com/RafaelSannn/MithrilZip/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/RafaelSannn/MithrilZip/releases/latest"><img src="https://img.shields.io/github/v/release/RafaelSannn/MithrilZip?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue.svg" alt="GPL-3.0-only License"></a>
  <img src="https://img.shields.io/badge/built%20with-Rust-dea584.svg" alt="Built with Rust">
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-2ea44f.svg" alt="Windows and Linux">
</p>

<p align="center">
  <a href="#download">Download</a> ·
  <a href="#hybrid-engine-benchmarks">Benchmarks</a> ·
  <a href="#themes">Themes</a> ·
  <a href="https://rafaelsannn.github.io/MithrilZip/">Website</a> ·
  <a href="docs/en.md">User Guide</a> ·
  <a href="docs/pt-br.md">Português (BR)</a> ·
  <a href="docs/es.md">Español</a>
</p>

---

Open an archive in milliseconds, preview files with `Space` without touching disk, edit inside `.zip`/`.7z`/`.tar`/`.wim` packages like a native file manager, or copy only the files you need (`Ctrl+C`) and paste straight into **Windows File Explorer**, **KDE Dolphin**, or any Linux file manager (`Ctrl+V`).

## What's New in 0.9.0

- **Hybrid Engine (Pure-Rust Fast-Path + Invisible `7zz` Fallback):** Zero-`unsafe` Rust backends handle single-volume `.zip` (`rayon` + `flate2`/`zlib-rs` + `crc32fast`) and streaming `.tar` / `.tar.gz` / `.tgz` / `.tar.bz2` / `.tbz2` / `.tar.xz` / `.txz` / `.tar.zst` / `.tzst` / `.zst` / `.gz` / `.bz2` / `.xz` (`tar` + `zstd`) with millisecond Central Directory listing, lock-free parallel extraction, and zero-spawn Quick Preview — automatically falling back to bundled `7zz`/`7z` for `.7z`, `.rar`, `.iso`, encrypted ZIPs, exotic methods, split volumes, and in-archive writes.
- **Direct In-Archive Manipulation:** Right-click inside an open archive (or use shortcuts) to **Preview** (`Space` / `Ctrl+P`), **Open externally / Open With…**, **Rename** (`F2`), **Remove** (`Del`), **Cut / Copy / Paste** (`Ctrl+X` / `Ctrl+C` / `Ctrl+V` — both internally and with Explorer/Dolphin), and **Add files or folders** (`Alt+A`) into the current subfolder. Toggle optional technical columns (**Rate %**, **CRC**, **Method**, **Mode**) and view a conditional collapsible **Comment** bar whenever an archive contains one. Read-only formats (`.rar`, `.iso`, multi-volume) keep actions visible but clearly disabled with tooltips.
- **Organic Extract Smart:** Automatically inspects the archive root (ignoring `__MACOSX`, `.DS_Store`, `Thumbs.db`, and `desktop.ini`): extracts directly for `1` useful root item or `2` loose root files, and creates a clean wrapper folder (stripping composite stems like `.tar.gz`, `.tar.zst`, `.part1.rar`, `.7z.001`) for `3+` items or `2` items containing a folder.
- **Transparent SHA-256 Auto-Update:** Lightweight GitHub Release check with a clickable top banner, live `0% → 100%` download progress modal with cancel, mandatory `SHA256SUMS.txt` verification before touching disk, atomic swap + automatic relaunch on Linux (`$APPIMAGE` and `~/.local/` anti-`ETXTBSY`) and Windows (`/RELAUNCH`), and safe read-only detection.
- **Native OS Integration & Live Progress:** Ordered right-click menus in **Windows Explorer** and **KDE Dolphin** with dedicated action icons, custom archive format MIME icons, compact silent extraction/compression cards, real percentage progress across tasks, built-in **SHA-256** verification, and **zero telemetry**.

## Hybrid Engine Benchmarks

Measured on CachyOS Linux (AMD Ryzen 7 5700X, 16 threads, `--release`, 1 warmup + 5 timed runs; median reported, end-to-end safety validation included). Full environment, methodology, and reproduction steps in [docs/benchmarks.md](docs/benchmarks.md).

| Scenario | MithrilZip Native | `7zz` | KDE `ark -b` | Speedup vs `7zz` | Speedup vs `ark` |
| --- | --- | --- | --- | --- | --- |
| **Cold listing** (10,000 files, `.zip`) | **8.8 ms** | 71.7 ms | N/A | **8.16×** | N/A |
| **Small-file extract** (5,000 files, ~100 MiB `.zip`) | **44.8 ms** | 285.8 ms | 376.5 ms | **6.39×** | **8.41×** |
| **Large extract `.zip`** (16 files, 256 MiB raw) | **32.7 ms** | 520.6 ms | 411.1 ms | **15.90×** | **12.56×** |
| **Large extract `.tar.zst`** (16 files, 256 MiB raw) | **271.4 ms** | 242.8 ms | 337.8 ms | **0.89×** | **1.24×** |
| **Quick Preview** (50 reads in 5,000-entry `.zip`) | **1.4 ms** | 175.6 ms | N/A | **122.43×** | N/A |

## Themes

MithrilZip ships with **11 built-in themes** (plus **System** auto-follow via Windows DWM / Linux XDG Desktop Portal), including accessibility-tested **Protanopia Comfort** palettes. Click any preview to inspect full size.

<table>
  <tr>
    <td align="center"><a href="docs/assets/themes/dark.webp"><img src="docs/assets/themes/dark.webp" width="240" alt="Dark theme"></a><br><sub><b>Dark</b></sub></td>
    <td align="center"><a href="docs/assets/themes/light.webp"><img src="docs/assets/themes/light.webp" width="240" alt="Light theme"></a><br><sub><b>Light</b></sub></td>
    <td align="center"><a href="docs/assets/themes/liquid-glass-dark.webp"><img src="docs/assets/themes/liquid-glass-dark.webp" width="240" alt="Liquid Glass Dark theme"></a><br><sub><b>Liquid Glass Dark</b></sub></td>
  </tr>
  <tr>
    <td align="center"><a href="docs/assets/themes/liquid-glass.webp"><img src="docs/assets/themes/liquid-glass.webp" width="240" alt="Liquid Glass theme"></a><br><sub><b>Liquid Glass</b></sub></td>
    <td align="center"><a href="docs/assets/themes/dracula.webp"><img src="docs/assets/themes/dracula.webp" width="240" alt="Dracula theme"></a><br><sub><b>Dracula</b></sub></td>
    <td align="center"><a href="docs/assets/themes/nord-frost.webp"><img src="docs/assets/themes/nord-frost.webp" width="240" alt="Nord Frost theme"></a><br><sub><b>Nord Frost</b></sub></td>
  </tr>
</table>

<details>
<summary>More built-in themes (5) — Catppuccin, Solarized &amp; Protanopia Comfort</summary>
<br>
<table>
  <tr>
    <td align="center"><a href="docs/assets/themes/catppuccin-mocha.webp"><img src="docs/assets/themes/catppuccin-mocha.webp" width="240" alt="Catppuccin Mocha theme"></a><br><sub><b>Catppuccin Mocha</b></sub></td>
    <td align="center"><a href="docs/assets/themes/solarized-dark.webp"><img src="docs/assets/themes/solarized-dark.webp" width="240" alt="Solarized Dark theme"></a><br><sub><b>Solarized Dark</b></sub></td>
    <td align="center"><a href="docs/assets/themes/cyberpunk-protanopia.webp"><img src="docs/assets/themes/cyberpunk-protanopia.webp" width="240" alt="Cyberpunk Protanopia Comfort theme"></a><br><sub><b>Cyberpunk (Protanopia Comfort)</b></sub></td>
  </tr>
  <tr>
    <td align="center"><a href="docs/assets/themes/arcane-protanopia.webp"><img src="docs/assets/themes/arcane-protanopia.webp" width="240" alt="Arcane Protanopia Comfort theme"></a><br><sub><b>Arcane (Protanopia Comfort)</b></sub></td>
    <td align="center"><a href="docs/assets/themes/paul-tol-muted.webp"><img src="docs/assets/themes/paul-tol-muted.webp" width="240" alt="Paul Tol Muted theme"></a><br><sub><b>Paul Tol – Muted</b></sub></td>
    <td></td>
  </tr>
</table>
</details>

## Download

All official builds are compiled exclusively by GitHub Actions and published with a unified `SHA256SUMS.txt` on [GitHub Releases](https://github.com/RafaelSannn/MithrilZip/releases).

### Windows (x64)

- **[Download MithrilZip-Setup-win-x64.exe](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe)** · [Release notes &amp; SHA256SUMS.txt](https://github.com/RafaelSannn/MithrilZip/releases)
- **WinGet:**
  ```powershell
  winget install RafaelSannn.MithrilZip
  ```
- Installs per-user (no admin required), bundles 7-Zip, registers optional Explorer context menus + custom format icons, and supports interactive SHA-256 auto-updates with automatic relaunch. Uninstall anytime via **Settings → Apps → Installed apps**.

### Linux (x64)

Built on Ubuntu 22.04 (`glibc >= 2.35`, OpenSSL 3) with static `engine/7zz` bundled, Wayland/X11 clipboard (`wl-copy` / `xclip` / `xsel`), FreeDesktop Trash, XDG Portal theme/accent sync, KDE Dolphin (`user-places.xbel`) &amp; GTK bookmarks, custom MIME icons, per-user `xdg-mime` associations (no `sudo`), and ordered KDE Dolphin service menus.

- **Universal AppImage (`zstd`-compressed, atomic SHA-256 auto-update):**
  ```bash
  chmod +x MithrilZip-*-linux-x64.AppImage
  ./MithrilZip-*-linux-x64.AppImage
  ```
- **Portable tarball + per-user installer (no `sudo`):**
  ```bash
  tar -xzf MithrilZip-*-linux-x64.tar.gz
  cd MithrilZip-*-linux-x64
  ./install.sh     # installs app, format icons, and auto-configures KDE Dolphin menus
                   # flags: --dolphin | --no-mime-icons  ·  remove cleanly with ./uninstall.sh
  ```

## Supported Formats & Quick Reference

- **Pure-Rust Fast-Path:** Single-volume `.zip`, `.tar`, `.tar.gz`/`.tgz`, `.tar.bz2`/`.tbz2`, `.tar.xz`/`.txz`, `.tar.zst`/`.tzst` and standalone `.gz`, `.bz2`, `.xz`, `.zst` streams (`.xz`/`.bz2` above 8 MiB packed are delegated to multi-threaded `7zz`, which benchmarked faster).
- **Open, Test &amp; Extract (`7zz` fallback):** `.7z`, `.rar`/`.rar5`, `.zipx`, `.tar.bz2`, `.tar.xz`, `.gz`, `.bz2`, `.xz`, `.cab`, `.iso`, `.wim`, `.rpm`, `.deb`, `.dmg`, and split multi-volume archives (`.part1.rar`, `.001`, `.r00`, `.z01` — opening any secondary volume automatically resolves volume 1 when present).
- **Create &amp; Edit:** Create `.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz`, `.wim` (with AES/password encryption for ZIP &amp; 7z, solid mode, and split volumes). Direct in-archive edit supported for single-volume `.zip`, `.7z`, `.tar`, and `.wim`.
- **CLI &amp; Automation:** `mithrilzip --version`, `mithrilzip --help`, and unattended `--batch-cli --dest <dir> -- <archives...>` (see [docs/en.md](docs/en.md) and [docs/dev.md](docs/dev.md)).

## Security, Code Signing Policy & Licenses

- **Code signing policy:** Official releases are built solely in public GitHub Actions (`.github/workflows/release.yml`), with repository owner `RafaelSannn` acting as Committer, Reviewer, and Approver. Applying for free open-source code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Until Authenticode signing is active, Windows SmartScreen may prompt on new releases — verify your download against `SHA256SUMS.txt`:
  ```powershell
  Get-FileHash .\MithrilZip-Setup-win-x64.exe -Algorithm SHA256
  ```
- **Privacy policy:** Zero telemetry, zero analytics, zero background data collection. Network access is limited strictly to optional HTTPS update checks against the official GitHub Releases API, and binaries are never downloaded until requested.
- **Governance &amp; Licenses:**
  - Source code: [GNU GPL v3.0 (`GPL-3.0-only`)](LICENSE) starting with `v0.10.0` (versions up to `v0.9.1` were released under the MIT License)
  - Brand name, logos &amp; visual assets (`assets/`): All Rights Reserved — see [TRADEMARKS.md](TRADEMARKS.md)
  - Third-party engines, Rust crates, icons &amp; palettes (including 7-Zip GNU LGPL v2.1+ / unRAR notice): [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)
  - Vulnerability reporting &amp; extraction safety guarantees: [SECURITY.md](SECURITY.md)
  - Contribution guidelines &amp; validation checklist: [CONTRIBUTING.md](CONTRIBUTING.md)

## Support

MithrilZip is free, open-source, and maintained independently. If it saves you time every day, you can support ongoing development on [Ko-fi](https://ko-fi.com/rafaelsannn).
