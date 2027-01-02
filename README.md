<div align="center">

<img src="docs/media/mithrilzip.png" width="84" height="84" alt="MithrilZip logo">

<h1>MithrilZip</h1>

<p><strong>Native Rust archive manager with a lock-free Hybrid Engine, hardened extraction, deep Windows &amp; Linux integration, and zero telemetry.</strong></p>

<p>
  <a href="https://github.com/RafaelSannn/MithrilZip/releases/latest"><img src="https://img.shields.io/github/v/release/RafaelSannn/MithrilZip?style=for-the-badge&amp;label=Release&amp;color=2ea44f" alt="Latest release"></a>
  <a href="https://github.com/RafaelSannn/MithrilZip/releases"><img src="https://img.shields.io/github/downloads/RafaelSannn/MithrilZip/total?style=for-the-badge&amp;label=Downloads&amp;color=0969da" alt="Total downloads"></a>
  <a href="https://github.com/RafaelSannn/MithrilZip/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/RafaelSannn/MithrilZip/ci.yml?branch=main&amp;style=for-the-badge&amp;label=CI" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--only-blue?style=for-the-badge" alt="GPL-3.0-only License"></a>
</p>

<p>
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20Linux-2ea44f?style=flat-square" alt="Windows and Linux">
  <img src="https://img.shields.io/badge/Built%20with-Rust-dea584?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Built with Rust">
  <img src="https://img.shields.io/badge/Runtime-No%20Electron-58a6ff?style=flat-square" alt="No Electron">
  <a href="#install"><img src="https://img.shields.io/badge/WinGet-RafaelSannn.MithrilZip-0078d4?style=flat-square&amp;logo=windows" alt="WinGet package"></a>
  <a href="#security--verification"><img src="https://img.shields.io/badge/Supply%20Chain-SLSA%20Provenance-8957e5?style=flat-square" alt="SLSA Provenance"></a>
</p>

<p>
  <a href="#install">Download</a> ·
  <a href="#install">Install</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#security--verification">Security</a> ·
  <a href="#architecture--for-developers">Architecture</a> ·
  <a href="https://rafaelsannn.github.io/MithrilZip/">Website</a> ·
  <a href="docs/en.md">User Guide</a> ·
  <a href="docs/pt-br.md">Português (BR)</a> ·
  <a href="docs/es.md">Español</a>
</p>

<br>

<img src="docs/assets/themes/dark.webp" width="820" alt="MithrilZip v0.11.4 Dark theme showing Native Rust Hybrid Engine and archive comment panel">

</div>

<details>
<summary><strong>Table of Contents</strong></summary>

- [Why MithrilZip](#why-mithrilzip)
- [What's New in v0.11.4](#whats-new-in-v0114)
- [See It in Action &amp; Themes](#see-it-in-action--themes)
- [Install](#install)
- [Security &amp; Verification](#security--verification)
- [Benchmarks](#benchmarks)
- [Architecture &amp; For Developers](#architecture--for-developers)
- [License, Trademarks &amp; Support](#license-trademarks--support)

</details>

---

## Why MithrilZip

> **16.64 MiB** stripped Rust binary · **8.0 ms** 10,000-file `.zip` cold listing · **17.49×** faster 256 MiB `.zip` extraction vs `7zz` · **119.38×** faster Quick Preview · **Zero telemetry**

<table>
  <tr>
    <td width="33%" valign="top">
      <strong>Hybrid Engine</strong><br>
      Zero-<code>unsafe</code> Rust fast-path for <code>.zip</code> (<code>rayon</code> + <code>zlib-rs</code>), streaming <code>.tar.*</code> / <code>.gz</code> / <code>.bz2</code> / <code>.xz</code> / <code>.zst</code> / <code>.lz4</code> / <code>.br</code>, native <code>.7z</code> listing &amp; preview, and <code>seek</code>-based <code>.iso</code> / <code>.deb</code> / <code>.cab</code>, with invisible fallback to bundled <code>7zz</code> for <code>.rar</code>, <code>.wim</code>, <code>.dmg</code>, encrypted packages, and variants outside the native subset.
    </td>
    <td width="33%" valign="top">
      <strong>Security-First Extraction</strong><br>
      Staged extraction with <code>BombGuardReader</code> (anti-decompression bomb), Zip-Slip / symlink / hardlink escape rejection, Windows reserved-name &amp; ADS guards, and automatic Mark-of-the-Web (<code>Zone.Identifier</code>) propagation.
    </td>
    <td width="33%" valign="top">
      <strong>Native &amp; Lightweight</strong><br>
      Pure Rust + <code>egui</code> desktop UI — no Electron, no WebView, no JVM. Launches instantly, previews files with <code>Space</code> in memory without writing temp files, and edits inside <code>.zip</code>/<code>.7z</code>/<code>.tar</code>/<code>.wim</code> like a file manager.
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <strong>Explorer &amp; Desktop Integration</strong><br>
      Copy selected files inside an archive (<code>Ctrl+C</code>) and paste straight into File Explorer or KDE Dolphin (<code>Ctrl+V</code>). Ordered context menus, custom format icons, organic <em>Extract Smart</em>, and silent compact progress cards.
    </td>
    <td width="33%" valign="top">
      <strong>Zero Telemetry</strong><br>
      No analytics, no crash beacons, no background uploads. The only optional network request is an HTTPS check against the official GitHub Releases API, downloading updates only on explicit user action.
    </td>
    <td width="33%" valign="top">
      <strong>Verifiable Builds</strong><br>
      Compiled exclusively in public GitHub Actions with <code>cargo-deny</code> + <code>cargo audit</code>, SHA-pinned workflows, unified <code>SHA256SUMS.txt</code>, and SLSA build provenance attestations.
    </td>
  </tr>
</table>

---

## What's New in v0.11.4

- **Native `seek`-based containers:** `.iso` (ISO 9660 and UDF via `hadris-iso` / `hadris-udf`), `.deb` (`ar` parser + the existing `.tar.*` engine for `control.tar.*` / `data.tar.*`), and `.cab` (`cab` crate: Store, MSZIP, LZX) support listing, Quick Preview (partial read by `seek`, no full-container extraction), extraction, and integrity test. Quantum, multi-cabinet CABs, solid MSZIP/LZX CAB folders with `>= 2` selected files (tuned from `8` to `1` in `v0.11.4` to eliminate $O(N^2)$ re-decompression), and anything the native parser rejects fall back cleanly to `7zz`.
- **Single-pass `.tar.*` and new codecs:** streaming extraction in one pass (`extract_direct`), plus native `lz4` and `brotli` (`.lz4`, `.tar.lz4`/`.tlz4`, `.br`, `.tar.br`/`.tbr`).
- **ZIP Level 2:** magic-byte routing (renamed ZIPs and `.apk`/`.jar`/`.epub`/`.docx`/… containers), Zstd-in-ZIP, and raw in-archive edits that copy compressed streams without recompression.
- **Native `.7z` (benchmark-gated):** listing, Quick Preview, and non-solid extraction run in pure Rust; solid archives, deep previews (beyond a 4 MiB solid scan budget), single blocks above 8 MiB packed, encrypted entries/headers, and BCJ2 transparently use `7zz`.
- **Audit hardening (`v0.11.1`–`v0.11.4`):** Win32 OLE clipboard handle/`STGMEDIUM`/overflow safety hardening, per-file `BombGuardReader` accounting and `mtime` restoration in `.cab`, explicit `ar` vs TAR routing in `.deb`, `384 MiB` unpacked safety cap on Linux updater tarballs, unified atomic `replace_path()`, and `sha2 0.11` deduplication (`-5` transitive crates).
- **Unchanged guarantees:** every native route enforces `#[forbid(unsafe_code)]`, `BombGuardReader`, `normalize` + `safe_path`, escaping symlink/hardlink rejection, conflict detection, truncation checks, cancellation, and Windows Mark-of-the-Web propagation.
- **Quarantined on `7zz` (permanent):** `.rar`/`.rar5`, `.wim`/`.esd`, `.dmg`, multi-volume sets, and archive creation.
- **Dependency note:** `hadris-iso`, `hadris-udf`, `hadris-fs`, and `hadris-storage` are pinned to `3.0.0-rc.5` (release candidate; the stable 2.x line has a different API). All are MIT-licensed and require Rust ≥ 1.89.
- **Binary size (`--release`):** `17,445,248` bytes (`16.64 MiB`) stripped with `lto = "thin"` and `codegen-units = 1`.

### Previously in v0.10.0

- **Pure-Rust Stream Codecs:** Unified zero-`unsafe` streaming backend for `.gz`, `.bz2`/`.tar.bz2`/`.tbz2`/`.tbz`, and `.xz`/`.tar.xz`/`.txz` (`flate2`/`zlib-rs`, `bzip2`/`libbz2-rs-sys`, `lzma-rust2`) with strict magic-byte validation and automatic fallback to multi-threaded `7zz` for `.xz`/`.bz2` above **8 MiB packed**.
- **Decompression Bomb Guard (`BombGuardReader`):** Protects all Pure-Rust stream decoders against anomalous expansion bombs (`250:1` ratio cap after `64 MiB` output; `64 GiB` ceiling), aborting cleanly and removing partial files.
- **Windows MotW &amp; Path/Link Hardening:** Propagates Windows Mark-of-the-Web (`Zone.Identifier` ADS) onto extracted files across all backends, and blocks escaping symlinks/hardlinks, `\\?\` prefixes, and (on Windows) Alternate Data Streams (`:`) and reserved device names (`CON`, `NUL`, `AUX`, `PRN`, `COM0–9`, `LPT0–9`).
- **Supply-Chain &amp; Governance:** Added `cargo-deny` (`advisories` + `licenses`), full-SHA pinned GitHub Actions, SLSA build provenance attestations (`actions/attest-build-provenance`), and transitioned source licensing to **`GPL-3.0-only`** with brand protection in [TRADEMARKS.md](TRADEMARKS.md).

---

## See It in Action & Themes

### Core Workflows

<table>
  <tr>
    <td align="center" width="50%">
      <a href="docs/media/app-en.jpg"><img src="docs/media/app-en.jpg" width="420" alt="Archive browsing, selective copy-paste, and inspector"></a><br>
      <sub><b>Archive Browser &amp; Selective Copy-Paste</b></sub>
    </td>
    <td align="center" width="50%">
      <a href="docs/media/browser-en.jpg"><img src="docs/media/browser-en.jpg" width="420" alt="Built-in file browser in Liquid Glass Dark"></a><br>
      <sub><b>Built-in File Browser (Liquid Glass Dark)</b></sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <a href="docs/media/associations-en.jpg"><img src="docs/media/associations-en.jpg" width="420" alt="Per-user default file associations dialog"></a><br>
      <sub><b>Per-User File Associations (No Admin / No Sudo)</b></sub>
    </td>
    <td align="center" width="50%">
      <a href="docs/media/batch-en.jpg"><img src="docs/media/batch-en.jpg" width="420" alt="Concurrent batch extraction report"></a><br>
      <sub><b>Concurrent Batch Extraction</b></sub>
    </td>
  </tr>
</table>

### Built-in Themes (11 + System Auto-Sync)

Follow Windows DWM / Linux XDG Desktop Portal automatically or choose from **11 built-in themes**, including accessibility-tested **Protanopia Comfort** palettes. Click any card to inspect full size.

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

---

## Install

All official artifacts are built exclusively by GitHub Actions and published on [GitHub Releases](https://github.com/RafaelSannn/MithrilZip/releases) with a unified `SHA256SUMS.txt`.

### Windows (x64)

```powershell
winget install RafaelSannn.MithrilZip
```

Or download the per-user installer directly (no administrator rights required): **[MithrilZip-Setup-win-x64.exe](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe)**.

### Linux (x64 — `glibc >= 2.35`, OpenSSL 3)

**Universal AppImage** (`zstd`-compressed, atomic SHA-256 auto-update):

```bash
chmod +x MithrilZip-*-linux-x64.AppImage
./MithrilZip-*-linux-x64.AppImage
```

**Portable tarball + per-user installer** (no `sudo`, includes custom MIME icons and KDE Dolphin service menus):

```bash
tar -xzf MithrilZip-*-linux-x64.tar.gz
cd MithrilZip-*-linux-x64
./install.sh
```

<details>
<summary>Advanced installation, CLI flags, supported formats &amp; auto-update details</summary>

- **Linux installer flags:** `./install.sh --dolphin` (force KDE Dolphin menus), `./install.sh --no-mime-icons` (keep system icon theme), `./uninstall.sh` (clean removal without deleting preferences).
- **Silent Windows Setup:** `MithrilZip-Setup-win-x64.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART` (never launches GUI; `/RELAUNCH` is reserved for the built-in updater).
- **CLI &amp; unattended batch:** `mithrilzip --version`, `mithrilzip --help`, and `mithrilzip --batch-cli --dest <dir> -- <archives...>`.
- **Supported formats:**
  - *Pure-Rust Fast-Path:* single-volume `.zip`, `.tar`, `.tar.gz`/`.tgz`, `.tar.zst`/`.tzst`, `.tar.lz4`, `.tar.br`, `.gz`, `.zst`, `.lz4`, `.br`, plus `.tar.bz2`/`.tbz2`/`.tbz`, `.tar.xz`/`.txz`, `.bz2`, and `.xz` up to `8 MiB` packed (larger `.xz`/`.bz2` archives auto-delegate to multi-threaded `7zz`).
  - *Native `seek` containers:* `.iso` (ISO 9660 / UDF), `.deb`, `.cab` (Store/MSZIP/LZX) and `.7z` listing/preview/non-solid extraction.
  - *Open, Test &amp; Extract (`7zz` fallback):* solid or deep-preview `.7z`, `.rar`/`.rar5`, `.zipx`, Quantum/multi-cabinet `.cab`, unrecognized `.iso`, `.wim`, `.rpm`, `.dmg`, encrypted ZIPs, exotic methods, and split multi-volume archives (`.part1.rar`, `.001`, `.r00`, `.z01` — opening any secondary volume automatically resolves volume 1 when present).
  - *Create &amp; Edit:* create `.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz`, `.wim` (with AES/password encryption, solid mode, and split volumes); direct in-archive editing (`F2` rename, `Del` remove, `Ctrl+X/C/V`, `Alt+A` subfolder add) for single-volume `.zip`, `.7z`, `.tar`, and `.wim`.
- **Interactive Auto-Update:** optional GitHub Releases banner with live `0% → 100%` progress, cancel button, mandatory `SHA256SUMS.txt` verification, atomic swap (`$APPIMAGE`, `~/.local/` anti-`ETXTBSY`, Windows `/RELAUNCH`), and automatic read-only install detection. See [docs/en.md](docs/en.md).

</details>

---

## Security & Verification

### Code Signing Policy & Verification

- **Code signing policy:** Official releases are built solely in public GitHub Actions (`.github/workflows/release.yml`), with repository owner `RafaelSannn` acting as Committer, Reviewer, and Approver. Applying for free open-source code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Until Authenticode signing is active, Windows SmartScreen may prompt on new releases — verify your download cryptographically before running:

```powershell
# Windows — verify SHA-256 against SHA256SUMS.txt from the GitHub Release
Get-FileHash .\MithrilZip-Setup-win-x64.exe -Algorithm SHA256
```

```bash
# Linux — verify SHA-256 against SHA256SUMS.txt
sha256sum -c SHA256SUMS.txt --ignore-missing

# SLSA Build Provenance — verify the artifact was built by this repository's GitHub Actions workflow
gh attestation verify MithrilZip-Setup-win-x64.exe --repo RafaelSannn/MithrilZip
```

- **Privacy policy:** Zero telemetry, zero analytics, zero background data collection. Network access is limited strictly to optional HTTPS update checks against the official GitHub Releases API, and binaries are never downloaded until requested.

### Supply-Chain & Extraction Defenses

- **Supply-chain gates:** Every CI and release build runs `cargo-deny` (`advisories` + `licenses` via [deny.toml](deny.toml)), `cargo audit` against RustSec, full-SHA pinned GitHub Actions, and `actions/attest-build-provenance` (SLSA) on release publishing.
- **Decompression bomb guard (`BombGuardReader`):** Pure-Rust stream decoders (`.gz`, `.bz2`, `.xz`, `.zst`, `.tar.*`) enforce an expansion-ratio ceiling (`250:1` once past `64 MiB` output) and a `64 GiB` hard cap, aborting immediately and deleting partial files on violation.
- **Path, link &amp; OS hardening:** Rejects Zip-Slip (`..`), absolute and `\\?\` paths, escaping symlinks/hardlinks, and on Windows blocks Alternate Data Streams (`:`) and reserved device names (`CON`, `NUL`, `AUX`, `PRN`, `COM0–9`, `LPT0–9`).
- **Windows Mark-of-the-Web (`Zone.Identifier`):** Automatically propagates the source archive's `Zone.Identifier` ADS onto extracted files across all backends.
- **Zero `unsafe` in native engine:** `src/archive/{native_zip,native_tar,native_7z,native_iso,native_deb,native_cab}.rs` are `#[forbid(unsafe_code)]`. Full disclosure policy in [SECURITY.md](SECURITY.md).

---

## Benchmarks

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/benchmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/benchmark-light.svg">
    <img src="docs/assets/benchmark-light.svg" width="860" alt="MithrilZip v0.11.4 Hybrid Engine benchmark comparison vs 7zz and KDE ark">
  </picture>
</div>

| Scenario | MithrilZip `v0.11.4` | `7zz 26.06` | KDE `ark -b` | Speedup vs `7zz` | Speedup vs `ark` |
| --- | ---: | ---: | ---: | ---: | ---: |
| **Cold listing** (10,000 files, `.zip`) | **8.0 ms** | 72.9 ms | N/A | **9.09×** | N/A |
| **Small-file extract** (5,000 files, `.zip`) | **43.1 ms** | 287.8 ms | 408.2 ms | **6.68×** | **9.48×** |
| **Large extract** (16 files, 256 MiB `.zip`) | **29.7 ms** | 520.3 ms | 411.4 ms | **17.49×** | **13.83×** |
| **Large extract** (16 files, 256 MiB `.tar.zst`) | **160.2 ms** | 250.3 ms | 350.7 ms | **1.56×** | **2.19×** |
| **Quick Preview** (50 reads, 5k `.zip`) | **1.3 ms** | 154.0 ms | N/A | **119.38×** | N/A |
| **Cold listing** (10,000 files, `.7z`) | **10.7 ms** | 39.7 ms | N/A | **3.71×** | N/A |
| **Quick Preview** (25 reads, `.7z` non-solid) | **7.0 ms** | 25.2 ms | N/A | **3.62×** | N/A |
| **Quick Preview** (5 reads, `.7z` solid) | **685.9 ms** | 629.9 ms | N/A | **0.92×** | N/A |
| **Solid extract** (1,000 files, 64 MiB `.7z`) | **455.1 ms** | 350.1 ms | N/A | **0.77×** | N/A |
| **Non-solid extract** (500 files, 16 MiB `.7z`) | **15.0 ms** | 95.6 ms | N/A | **6.38×** | N/A |
| **Cold listing** (500 files, 32 MiB `.iso`) | **0.7 ms** | 2.6 ms | N/A | **3.95×** | N/A |
| **Extract** (500 files, 32 MiB `.iso`) | **20.1 ms** | 18.2 ms | N/A | **0.91×** | N/A |
| **Quick Preview** (25 seek reads, 32 MiB `.iso`) | **0.7 ms** | 19.5 ms | N/A | **27.83×** | N/A |
| **Cold listing** (250 files, `.deb` `data.tar.gz`) | **13.5 ms** | 30.2 ms | N/A | **2.24×** | N/A |
| **Extract** (250 files, 16 MiB `.deb`) | **32.5 ms** | 30.6 ms | N/A | **0.94×** | N/A |
| **Quick Preview** (10 reads, 16 MiB `.deb`) | **58.5 ms** | 300.0 ms | N/A | **5.13×** | N/A |
| **Cold listing** (64 files, solid MSZIP `.cab`) | **0.1 ms** | 0.9 ms | N/A | **6.73×** | N/A |
| **Extract** (8 files, 8 MiB `.cab` `7zz` fallback) | **24.6 ms** | 19.1 ms | N/A | **0.78×** | N/A |
| **Extract** (64 files, 8 MiB `.cab` `7zz` fallback) | **24.8 ms** | 19.7 ms | N/A | **0.80×** | N/A |

<details>
<summary>Full methodology, hardware specs, stream codecs (<code>.gz</code>/<code>.bz2</code>/<code>.xz</code>), caveats &amp; reproduction</summary>

- **Environment:** CachyOS Linux (`7.4.0-6-cachyos`), AMD Ryzen 7 5700X (8C / 16T), 15.5 GiB RAM, `rustc 1.99.1`, `7-Zip (z) 26.06 (x64)`, `ark 26.12.0`.
- **Binary size (`--release`, `strip = true`, `lto = "thin"`, `codegen-units = 1`):** `16.64 MiB` (`17,445,248` bytes).
- **Methodology:** Deterministic synthetic corpus in `/tmp/mithrilzip-bench` (removed on exit). Every engine runs **1 warmup + 5 timed runs** into a fresh empty directory; median wall time is reported.
- **Standalone stream codecs (`v0.10.0`, 48 MiB text payload, `--release`, best of 3):** `.gz` **213 ms** vs `7zz` 225 ms (**1.06× faster**, RSS 12/12 MiB); `.bz2` 2290 ms vs `7zz` **595 ms** (RSS 12/12 MiB); `.xz` 1135 ms vs `7zz` **348 ms** (RSS 17/12 MiB).
- **Honest caveats:**
  1. Single-pass `extract_direct` improved 256 MiB `.tar.zst` from `274.1 ms` (`0.92×` in `v0.10.0`) to **`160.2 ms`** (**`1.56×` vs `7zz`**, **`2.19×` vs `ark -b`**).
  2. On solid `.7z` (64 MiB LZMA2), pure-Rust extraction (`455.1 ms` vs `350.1 ms`, `0.77×`) and deep solid preview (`685.9 ms` vs `629.9 ms`, `0.92×`) trail `7zz`'s ASM LZMA2 decoder — therefore `Auto` mode delegates solid `.7z` extraction and deep solid previews (> 4 MiB scan budget) to `7zz`, while keeping `.7z` listing (`3.71×`), non-solid preview (`3.62×`), and non-solid extraction (`6.38×`) native.
  3. Single-threaded pure-Rust `.xz` (`lzma-rust2`) and `.bz2` (`bzip2`/`libbz2-rs-sys`) decoders are >3× slower than multi-threaded `7zz` on large files — therefore MithrilZip automatically delegates `.xz`/`.bz2` (and `.tar.xz`/`.tar.bz2`) above **8 MiB packed** to `7zz`, keeping smaller archives native with zero process spawn.
  4. On `.cab`, native listing (`6.73×`), single-file extraction, `Store` folders, and Quick Preview stay 100% native, while extracting `>= 2` files from a compressed solid MSZIP/LZX folder delegates to `7zz` in a single pass (`24.6 ms` / `0.78×` for 8 files, down from `47.2 ms` / `0.42×` when native, and `24.8 ms` / `0.80×` for 64 files).
  5. All extraction numbers include Zip-Slip, symlink, `BombGuardReader`, CRC-32, and post-extraction staging verification.
- **Reproduce locally:**
  ```bash
  ./scripts/benchmark.sh
  ```
  Full tables and history in [docs/benchmarks.md](docs/benchmarks.md).

</details>

---

## Architecture & For Developers

```mermaid
flowchart TD
    A["Input Archive"] --> B["probe_backend() — magic bytes + extension + size"]
    B -->|".zip (single-volume, PK magic)"| C["NativeZipBackend (rayon + zlib-rs + crc32fast)"]
    B -->|".tar / .gz / .zst / .bz2 ≤8MiB / .xz ≤8MiB"| D["NativeTarBackend (Codec + BombGuardReader)"]
    B -->|".7z (7z magic)"| H["NativeSevenZipBackend (list / preview / non-solid)"]
    B -->|".iso ISO9660 / UDF"| I["NativeIsoBackend (seek)"]
    B -->|".deb (ar magic)"| J["NativeDebBackend (ar + NativeTar core)"]
    B -->|".cab (MSCF magic)"| K["NativeCabBackend (Store / MSZIP / LZX)"]
    B -->|".rar / .wim / .dmg / split / encrypted / large .xz & .bz2"| E["SevenZipBackend (isolated 7zz / 7z child)"]
    H -->|"Solid / deep preview / encrypted / BCJ2"| E
    I -->|"Unsupported image"| E
    J -->|"Unsupported member"| E
    K -->|"Quantum / multi-cabinet"| E
    C -->|"Exotic method or encrypted"| E
    D -->|"Magic mismatch or unsupported"| E
    C --> F["Isolated Staging + Path/Link verify()"]
    D --> F
    H --> F
    I --> F
    J --> F
    K --> F
    E --> F
    F --> G["Atomic Publish + Windows MotW (Zone.Identifier)"]
```

### Repository Layout

| Path | Responsibility |
| --- | --- |
| `src/archive/` | Hybrid engine (`backend.rs`, `native_zip.rs`, `native_tar.rs` + `BombGuardReader`, `native_7z.rs`, `native_iso.rs`, `native_deb.rs`, `native_cab.rs`, `exec.rs` + MotW, `listing.rs`, `preview.rs`). |
| `src/desktop/` | `egui` desktop UI, Quick Preview panel, compact silent extract/compress cards, CLI dispatcher. |
| `src/associations/` | Per-user Windows (`HKCU` / `UserChoice` / localized `MUIVerb`) and Linux (`xdg-mime` / KDE Dolphin) integration. |
| `src/update.rs` | Optional HTTPS GitHub Releases updater with mandatory `SHA256SUMS.txt` check and atomic swap. |
| `tests/native_containers.rs` | `.iso` (ISO 9660 / UDF), `.deb` and `.cab` list/preview/extract/test, path traversal, escaping links, truncation and fallback. |
| `tests/hybrid_engine.rs` | Native vs `7zz` byte-for-byte parity, fallback, cancellation, decompression bomb, and adversarial path/link tests. |
| `scripts/` | Windows/Linux packaging (`Empacotar-Windows.ps1`, `package-linux.sh`) and reproducible benchmarks (`benchmark.sh`). |

### Build & Test

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

See [docs/dev.md](docs/dev.md) for Windows/Linux prerequisites, overlay hooks (`MITHRILZIP_OVERLAY_DIR`), and packaging guides, and [CONTRIBUTING.md](CONTRIBUTING.md) for PR rules and the CLA.

---

## License, Trademarks & Support

- **Source code:** Licensed under the **[GNU General Public License v3.0 (`GPL-3.0-only`)](LICENSE)** starting with `v0.10.0`. Earlier releases up to `v0.9.1` were published under the MIT License.
- **Trademarks &amp; brand assets:** The **MithrilZip** name, logos, and artwork in `assets/` are **All Rights Reserved** and excluded from GPLv3 — unofficial forks must use a distinct name, icon, and package ID. See **[TRADEMARKS.md](TRADEMARKS.md)**.
- **Third-party notices:** Bundled 7-Zip (`GNU LGPL v2.1+` + unRAR restriction), Rust crates, icons, and color palettes are documented in **[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)**.
- **Support:** MithrilZip is free, open-source, and independently maintained. If it saves you time every day, you can support development on [Ko-fi](https://ko-fi.com/rafaelsannn).
