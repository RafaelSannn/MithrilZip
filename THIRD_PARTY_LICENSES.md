# Third-Party Licenses & Notices

**MithrilZip** source code is licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-only`) starting with `v0.10.0` (versions up to `v0.9.1` were released under the MIT License). The MithrilZip name, logos, and artwork in `assets/` remain All Rights Reserved under [TRADEMARKS.md](TRADEMARKS.md).

Official MithrilZip releases bundle or link against third-party software, icon sets, and color palettes. Each component retains its own upstream license listed below.

---

## 1. Bundled External Engine

### 7-Zip (`7z` / `7zz`) — Igor Pavlov
- **Website:** https://www.7-zip.org/
- **Source:** https://github.com/ip7z/7zip/releases/tag/26.06
- **License:** **GNU LGPL v2.1+**, with BSD-3-Clause components and **Alexander Roshal's unRAR license restriction** (the unRAR source code may not be used to re-create the RAR compression algorithm).
- **How MithrilZip uses it:** MithrilZip runs `7z` (Windows) or `7zz` (Linux) strictly as a **separate child process** for quarantined formats and operations outside the pure-Rust Hybrid Engine fast-path (`.rar`/`.rar5`, `.wim`/`.esd`, `.dmg`, solid/encrypted/BCJ2 `.7z`, Quantum/spanned/large-solid `.cab`, large `.xz`/`.bz2` > 8 MiB packed, encrypted ZIPs, split volumes, and archive creation/mutations). Official packages include `engine/License.txt`, `engine/copying.txt`, and on Windows the corresponding upstream source archive (`engine/7z2606-src.7z`).
- **License text:** https://www.7-zip.org/license.txt

---

## 2. Core Rust Dependencies (Hybrid Engine, UI & Platform)

Exact versions and SPDX expressions verified against `Cargo.lock` for MithrilZip. All Rust dependencies use permissive open-source licenses allowed in `deny.toml` and compatible with `GPL-3.0-only` distribution.

| Crate | Version | SPDX License | Role in MithrilZip | Upstream |
| --- | --- | --- | --- | --- |
| `zip` | `9.10.1` | `MIT` | Pure-Rust ZIP Central Directory & entry reader | https://github.com/zip-rs/zip2 |
| `flate2` | `1.1.11` | `MIT OR Apache-2.0` | Deflate/Gzip streaming decompression | https://github.com/rust-lang/flate2-rs |
| `zlib-rs` | `0.6.9` | `Zlib` | High-speed pure-Rust zlib backend for `flate2` | https://github.com/trifectatechfoundation/zlib-rs |
| `bzip2` / `libbz2-rs-sys` | `0.6.1` / `0.2.8` | `MIT OR Apache-2.0` / `bzip2-1.0.6` | Pure-Rust BZip2 streaming decompression | https://github.com/trifectatechfoundation/bzip2-rs |
| `lzma-rust2` | `0.27.0` | `Apache-2.0` | Pure-Rust XZ/LZMA2 streaming decompression | https://github.com/hasenbanck/lzma-rust2 |
| `lz4_flex` | `1.0.1` | `MIT` | Pure-Rust LZ4 frame streaming decompression | https://github.com/pseitz/lz4_flex |
| `brotli` | `9.1.6` | `BSD-3-Clause AND MIT` | Pure-Rust Brotli streaming decompression | https://github.com/dropbox/rust-brotli |
| `sevenz-rust2` | `0.30.0` | `Apache-2.0` | Pure-Rust `.7z` listing, preview, and non-solid extraction | https://github.com/hasenbanck/sevenz-rust |
| `hadris-iso` / `hadris-udf` / `hadris-fs` / `hadris-storage` | `3.0.0-rc.5` | `MIT` | Pure-Rust seek-based ISO 9660 and UDF image readers | https://github.com/hxyulin/hadris |
| `cab` / `lzxd` | `0.6.0` / `0.2.7` | `MIT` / `MIT OR Apache-2.0` | Pure-Rust Microsoft Cabinet (Store, MSZIP, LZX) reader | https://github.com/mdsteele/rust-cab |
| `tar` | `0.4.47` | `MIT OR Apache-2.0` | Single-pass TAR stream reader | https://github.com/composefs/tar-rs |
| `zstd` / `zstd-safe` | `0.14.6` / `8.5.0` | `BSD-3-Clause` | Zstandard stream decompression bindings | https://github.com/gyscos/zstd-rs |
| `zstd-sys` | `2.2.1+zstd.1.6.0` | `BSD-3-Clause AND BSD-2-Clause` | Upstream Meta Zstandard C library (BSD-3-Clause) | https://github.com/facebook/zstd |
| `rayon` | `1.12.0` | `MIT OR Apache-2.0` | Lock-free parallel extraction & integrity checks | https://github.com/rayon-rs/rayon |
| `crc32fast` | `1.5.6` | `MIT OR Apache-2.0` | SIMD-accelerated CRC-32 verification | https://github.com/srijs/rust-crc32fast |
| `eframe` / `egui` | `0.34.3` | `MIT OR Apache-2.0` | Immediate-mode desktop GUI framework | https://github.com/emilk/egui |
| `egui-phosphor` | `0.12.0` | `MIT OR Apache-2.0` | Embedded Phosphor Icons font bindings | https://github.com/amPerl/egui-phosphor |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | In-memory PNG/JPEG/BMP/ICO decoding for Quick Preview | https://github.com/image-rs/image |
| `rfd` | `0.16.1` | `MIT` | Native OS file & folder picker dialogs | https://github.com/PolyMeilex/rfd |
| `ureq` | `3.5.2` | `MIT OR Apache-2.0` | HTTPS client for optional GitHub Releases update check | https://github.com/algesten/ureq |
| `sha2` | `0.11.3` | `MIT OR Apache-2.0` | SHA-256 verification for files and auto-updates | https://github.com/RustCrypto/hashes |
| `semver` | `1.0.28` | `MIT OR Apache-2.0` | Semantic version comparison for updater | https://github.com/dtolnay/semver |
| `serde` / `serde_json` | `1.0.230` / `1.0.157` | `MIT OR Apache-2.0` | GitHub Release metadata parsing | https://github.com/serde-rs/serde |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | Isolated staging directories for safe extraction | https://github.com/Stebalien/tempfile |
| `rustix` | `1.1.6` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | Safe Linux filesystem syscalls | https://github.com/bytecodealliance/rustix |
| `windows` / `windows-core` / `windows-sys` | `0.62.2` / `0.61.2` | `MIT OR Apache-2.0` | Windows Shell, COM, DWM Acrylic, Job Objects & WinTrust | https://github.com/microsoft/windows-rs |
| `clipboard-win` | `5.4.3` | `BSL-1.0` | Windows clipboard interop | https://github.com/DoumanAsh/clipboard-win |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | Native window handle interop | https://github.com/rust-windowing/raw-window-handle |
| `embed-resource` | `3.0.12` | `MIT` | Windows `.rc` icon/manifest embedding at build time | https://github.com/nabijaczleweli/rust-embed-resource |

---

## 3. Icons, Workflow References & Color Palettes

- **Phosphor Icons** — MIT License (https://github.com/phosphor-icons/core)
- **NanaZip** — MIT License, M2-Team & contributors (workflow reference for Explorer smart extraction; https://github.com/M2Team/NanaZip)
- **Dracula Theme** — MIT License, Zeno Rocha & contributors (https://draculatheme.com)
- **Nord (Nord Frost)** — MIT License, Sven Greb / Arctic Ice Studio (https://www.nordtheme.com)
- **Catppuccin (Catppuccin Mocha)** — MIT License, Catppuccin community (https://catppuccin.com)
- **Solarized (Solarized Dark)** — MIT License, Ethan Schoonover (https://ethanschoonover.com/solarized/)
- **Paul Tol – Muted** — Paul Tol, SRON (colorblind-safe qualitative palette; https://sronpersonalpages.nl/~pault/)
- **MithrilZip Original / Adapted Palettes & File-Type Icons** — *Liquid Glass*, *Liquid Glass Dark*, *Cyberpunk (Protanopia Comfort)*, and *Arcane (Protanopia Comfort)* palettes are part of the GPL-3.0-only source; official logos and file-type icons in `assets/` are All Rights Reserved under [TRADEMARKS.md](TRADEMARKS.md).
