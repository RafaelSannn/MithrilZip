# Build and contribute

[README](../README.md) · [User guide](en.md) · [Website](https://rafaelsannn.github.io/MithrilZip/)

## Build on Windows

Install stable Rust and a Windows linker with a resource compiler. For the MSVC target, install the Visual Studio C++ build tools and Windows SDK. For the GNU target, use a compatible MinGW toolchain with `windres`. The published installer bundles its runtime dependencies. [Install Rust](https://rust-lang.org/tools/install/)

Run these commands from the repository root. The setup scripts download and verify the 7-Zip and Inno Setup build inputs.

```powershell
.\scripts\Preparar-7Zip.ps1
.\scripts\Preparar-InnoSetup.ps1
$env:MITHRILZIP_7ZIP = (Resolve-Path .\.tools\7zip\7z.exe).Path
cargo run --locked
cargo test --locked
.\scripts\Empacotar-Windows.ps1
```

The packaging script writes `MithrilZip-Setup-win-x64.exe` and `SHA256SUMS.txt` to `dist`. Use `-Cargo`, `-Target`, or `-SkipBuild` for a different toolchain or an existing build. The optional `-Repository owner/repository` argument configures the release source for the built-in updater. GitHub Actions sets the official repository during release builds.

For unattended installation, use `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`. Setup follows the Windows display language and offers a language selection dialog. Upgrades reuse the previous installer language by default. Use `/LANG=en`, `/LANG=ptbr`, or `/LANG=es` to select it explicitly. Explorer menu labels use the installer language. [Inno Setup options](https://jrsoftware.org/ishelp/topic_setupcmdline.htm)

## Project layout

| Path | Responsibility |
| --- | --- |
| `src/archive/` | Hybrid archive engine (`backend.rs` `ArchiveBackend` trait & magic-byte dispatcher; `#[forbid(unsafe_code)]` backends: `native_zip.rs` parallel `.zip` + Zstd-in-ZIP + raw edits, `native_tar.rs` single-pass `.tar.*` + `.gz`/`.bz2`/`.xz`/`.zst`/`.lz4`/`.br` + `BombGuardReader`, `native_7z.rs` benchmark-gated `.7z`, `native_iso.rs` seek-based ISO 9660/UDF, `native_deb.rs` seek-based `ar` + `native_tar` reuse, `native_cab.rs` Store/MSZIP/LZX; plus `exec.rs` 7-Zip child hardening/MotW, `listing.rs` parser/verification, `preview.rs` bounded streaming). |
| `src/desktop/` | The egui interface, CLI dispatch, compact extract/compress window, Quick Preview (`preview.rs`), dialogs, selection, navigation, and cancellable background work. |
| `src/fs_browser/` | Built-in file browser, OS visibility rules, XDG/Windows standard places, Quick Access / KDE & GTK bookmarks, and drives. |
| `src/associations/` | Per-user file associations split into `mod.rs` (specs/API), `win.rs` (Windows HKCU/`UserChoice`), and `linux.rs` (`xdg-mime`/`mimeapps.list` + KDE Dolphin menus). |
| `src/platform.rs` | Temporary storage, safe publish, FreeDesktop Trash / Windows Recycle Bin, and OS integration helpers. |
| `src/clipboard/` | Windows OLE virtual-file clipboard & drag-out, plus Linux Wayland/X11 clipboard (`wl-copy` / `xclip` / `xsel`). |
| `src/theme.rs` | Light, dark, accessible, glass, and optional overlay palettes, Windows/XDG Portal system theme & accent detection, and saved appearance. |
| `src/performance.rs` | CPU and memory sampling, Windows/Linux SSD/NVMe detection, engine resource budgets, and parallel extraction eligibility. |
| `src/update.rs` | Stable release detection, URL and SHA-256 verification, Windows auto-install, atomic Linux AppImage self-update, and overlay redirect support. |
| `src/overlay_spec.rs` | Zero-dependency parser for optional build-time `MITHRILZIP_OVERLAY_DIR/edition.toml`. |
| `src/i18n.rs` | Language resolution and the stored user preference. |
| `scripts/Menu-Explorer.ps1` | Windows supported extensions, context-menu commands, and per-user file associations. Run with `-Action Plan` to preview the commands. |
| `scripts/New-ArchiveIcons.ps1` | Generates Windows `.ico` file-type icons from the original RAR artwork and the format list. |
| `scripts/prepare-7zip-linux.sh` | Downloads and SHA-256-verifies the static Linux `7zzs` (`engine/7zz`) binary. |
| `scripts/generate-archive-icons-linux.py` | Generates multi-size Linux app icons, 24 archive format MIME PNGs from `assets/mithrilzip-rar.ico`, and `mithrilzip-mime.xml`. |
| `scripts/package-linux.sh` | Builds the Linux x64 portable tarball (`install.sh` / `uninstall.sh`), `zstd`-compressed universal AppImage, and `SHA256SUMS-linux.txt` (with optional `MITHRILZIP_OVERLAY_DIR` support). |
| `integration/windows/MithrilZip.iss` | The per-user Windows installer, shortcuts, and uninstaller. |
| `integration/linux/mithrilzip-dolphin*.desktop` | KDE Dolphin service menus for archive actions (`open`, extract, batch, test, SHA-256) and compression (`--add`, `.zip`, `.7z`). |
| `tests/archive.rs`, `tests/hybrid_engine.rs` & `tests/native_containers.rs` | Integration tests covering CLI mutations, byte-for-byte native vs 7-Zip parity, transparent fallback, `.iso`/`.udf`/`.deb`/`.cab` round-trips, adversarial Zip Slip/symlink/hardlink/bomb security, parallel cancel, and `#[ignore = "stress"]` workloads. |
| `scripts/benchmark.sh` & `examples/bench_engine.rs` | Reproducible `--release` benchmark harness comparing MithrilZip Native vs `7zz` vs `ark -b` (results in [docs/benchmarks.md](benchmarks.md)). |

The app passes separate arguments to 7-Zip and sends passwords through standard input. Selective extraction stages and checks files before copying them to their destination. The official Windows build also includes the 7-Zip licenses and corresponding source archive.

## Linux and Dolphin

Install stable Rust, the platform development packages required by eframe (`X11`, `Wayland`, `OpenGL`, `OpenSSL 3`), and for packaging also `python3`, `python3-pil` (Pillow), `fonts-dejavu-core`, `desktop-file-utils`, and `shared-mime-info`. [eframe build notes](https://github.com/emilk/egui/tree/main/crates/eframe)

Run these commands from the repository root to fetch the static Linux 7-Zip engine, run tests, and build the portable tarball and AppImage in `dist/`:

```bash
./scripts/prepare-7zip-linux.sh
MITHRILZIP_7ZIP="$PWD/.tools/7zip-linux/engine/7zz" cargo test --locked
./scripts/package-linux.sh
```

Inside the extracted portable tarball, `./install.sh` installs for the current user without `sudo`:
- Binary and bundled static `engine/7zz` in `~/.local/lib/mithrilzip` + symlink in `~/.local/bin/mithrilzip`.
- Multi-size app icons (`48x48`, `128x128`, `256x256`) and 24 custom archive format MIME icons (`hicolor/{48x48,256x256}/mimetypes/mithrilzip-*.png`) plus `~/.local/share/mime/packages/mithrilzip.xml` (pass `--no-mime-icons` to keep your desktop theme's archive icons).
- Desktop launcher (`mithrilzip.desktop`) and, automatically when KDE/Dolphin is detected (or with `--dolphin`), both executable (`0755`) KDE Dolphin service menus (`mithrilzip-dolphin.desktop` and `mithrilzip-dolphin-compress.desktop`).
- Cache refresh (`update-mime-database`, `update-desktop-database`, `gtk-update-icon-cache`, `kbuildsycoca6`/`5`, and the `org.kde.KIconLoader.iconChanged` D-Bus signal).

Run `./uninstall.sh` to remove all installed files and restore desktop/MIME caches.

Linux builds support selective copy-paste (`Ctrl+C` → `Ctrl+V`) into file managers via `wl-copy` (Wayland) or `xclip`/`xsel` (X11), drag-in, FreeDesktop Trash, XDG Portal theme/accent detection, SSD/NVMe detection, Quick Access bookmarks from KDE (`user-places.xbel`) and GTK (`bookmarks`), and per-user `xdg-mime` associations (resolving `APPIMAGE` when run from an AppImage). External drag-out from the archive window remains Windows-only because `winit`/`egui` on Wayland does not expose `wl_data_device::start_drag`. [Dolphin service menu guide](https://develop.kde.org/docs/apps/dolphin/service-menus/)

## Language selection

The app supports English, Brazilian Portuguese, and Spanish. Starting with 0.3.4, it chooses the language from the first available source in this order.

1. A supported `MITHRILZIP_LANG` override, such as `pt-BR`, `en`, or `es`.
2. A choice saved through the language selector. Choose **System language** to clear the saved choice.
3. The current Windows user's preferred display languages. A Linux build reads the message locale from `LC_ALL`, `LC_MESSAGES`, or `LANG`.
4. English.

The app maps regional variants to their supported language. For example, `es-MX` selects Spanish and `pt-PT` selects Brazilian Portuguese. The operating system chooses the language of native dialogs. Diagnostics provided by 7-Zip may appear in English. [Windows display language API](https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getuserpreferreduilanguages)

Windows uses the file icon from the selected default association. If an upgrade keeps the old generic MithrilZip association for an extension, select MithrilZip again under **Settings → Apps → Default apps** to use the new icon. [Windows file associations](https://learn.microsoft.com/en-us/windows/win32/shell/fa-file-types)

## Validate and publish

Open **Actions → Release → Run workflow**. Leave the tag field blank to run a dry-run across both the Windows VM (`build`) and the Ubuntu 22.04 container (`build-linux`: `GLIBC <= 2.35`, portable tarball, AppImage, icons, MIME XML, and `install.sh`/`uninstall.sh` smoke tests). GitHub Actions keeps the resulting packages as run artifacts for testing without creating a release.

To publish, update `Cargo.toml` and `Cargo.lock` to the same stable version and push a matching signed tag such as `v0.11.3`. An existing release tag can also be supplied through **Run workflow**. Once both `build` and `build-linux` pass, the `publish` job creates a unified `SHA256SUMS.txt` and uploads the Windows installer, Linux `.tar.gz`, and Linux `.AppImage` together to the GitHub Release. [GitHub release CLI](https://cli.github.com/manual/gh_release_create)

### Automated WinGet updates (`RafaelSannn.MithrilZip`)

After `publish` succeeds on a stable tag (`refs/tags/v*` without a prerelease `-` suffix), the `winget` job runs `vedantmgoyal9/winget-releaser@v2` (`identifier: RafaelSannn.MithrilZip`, `installers-regex: '^MithrilZip-Setup-win-x64\.exe$'`) using the repository secret `WINGET_TOKEN` (a GitHub PAT with `public_repo` scope). This job **updates** the existing `RafaelSannn.MithrilZip` package in `microsoft/winget-pkgs`, so it requires the initial manual WinGet submission PR to be merged first. On dry-runs, prereleases, or forks without `WINGET_TOKEN`, the job skips cleanly without failing the workflow.

The updater verifies HTTPS downloads using the digest in the official release metadata (or `SHA256SUMS.txt` on Linux). On Windows it launches the installer before closing after 15 seconds of inactivity; on Linux, when running from a writable `$APPIMAGE`, it downloads into a temporary file in the same directory, verifies SHA-256, applies `0755` + `sync_all()`, atomically replaces `$APPIMAGE` via `rename`, and shows **Restart now**. Non-AppImage or read-only installs fall back to a release-page link.

## Build-time overlay hook (`MITHRILZIP_OVERLAY_DIR`)

MithrilZip supports an optional, strictly build-time overlay directory via `MITHRILZIP_OVERLAY_DIR` so downstream editions can inject custom branding or a custom theme without storing private assets in the public repository.

When `MITHRILZIP_OVERLAY_DIR` is **unset**, the build is 100% identical to the standard public build.

When `MITHRILZIP_OVERLAY_DIR=/path/to/overlay` is **set**, `build.rs`, `scripts/package-linux.sh`, and `scripts/Empacotar-Windows.ps1` read the following optional inputs:

- `edition.toml`:
  ```toml
  product_name = "My Edition"           # optional display & sanitized artifact base name
  default_theme = "system"              # optional fallback theme key when none is saved
  default_dark_theme = "custom-dark"    # optional theme id used by System/Auto when OS is dark
  default_light_theme = "custom-light"  # optional theme id used by System/Auto when OS is light
  update_redirect_url = "https://..."   # optional HTTPS URL; checks versions but skips auto-download and opens this URL

  [[themes]]                            # one or more custom themes (legacy [palette] also supported)
  id = "custom-dark"                    # lowercase ASCII slug (a-z0-9-)
  label = "Custom Dark"                 # Theme menu label
  mode = "dark"                         # "dark" | "light"
  base = "#10191c"
  top = "#18272b"
  depth = "#0b1214"
  card = "#162428"
  list = "#121d20"
  control = "#1d2e33"
  hover = "#263c42"
  line = "#324c54"
  text = "#e8f3f1"
  muted = "#9eb5b0"
  accent = "#2ea884"
  accent_end = "#1b8a6b"
  accent_ink = "#ffffff"
  link = "#3ec89e"                      # optional hyperlink/accent-text override (defaults to accent)
  selection_bg = "#1f473c"              # alias: selection
  selection_border = "#3ec89e"          # alias: selected_line
  border_accent = "#3ec89e"             # optional 1px hairline accent for cards, buttons, inputs, progress & selection
  border_subtle = "#283a40"             # optional subtle card/panel border override (defaults to line)
  progress_fill = "#3ec89e"             # optional progress bar primary fill override (defaults to accent)
  success = "#2ea884"
  error = "#e05a6d"
  warning = "#e0a94c"
  ```
- `assets/mithrilzip.ico` (optional): overrides the Windows executable and installer icon.
- `assets/mithrilzip.png` (optional): overrides the embedded window icon and Linux hicolor/AppImage icon.
- `assets/mithrilzip-rar.ico` (optional): overrides the Windows/Linux archive format icon template.
- `ext/mod.rs` (optional): Rust extension module compiled into `crate::theme::overlay::ext` (exposing `pub fn on_startup()` and `pub fn paint_window_accent(ui: &eframe::egui::Ui, theme: crate::theme::Theme)`). When absent in public builds, `build.rs` emits zero-cost inline no-op stubs.

`build.rs` emits `cargo:rerun-if-env-changed=MITHRILZIP_OVERLAY_DIR` and `cargo:rerun-if-changed` directives for every overlay input, generates `$OUT_DIR/overlay_config.rs`, enables `cfg(mithrilzip_overlay_theme)` whenever `[[themes]]` (or legacy `theme_id`/`theme_label`) defines at least one theme (ordered right after `System` in **Settings → Theme**), and enables `cfg(mithrilzip_overlay_ext)` when `ext/mod.rs` is present. Packaging scripts (`scripts/package-linux.sh` and `scripts/Empacotar-Windows.ps1` + `integration/windows/MithrilZip.iss`) sanitize `product_name` into the output artifact prefix (`<Slug>-Setup-win-x64.exe`, `<Slug>-<ver>-linux-x64.AppImage`, `<Slug>-<ver>-linux-x64.tar.gz`). When `update_redirect_url` is set, `src/update.rs` continues querying GitHub Releases for newer stable versions but never downloads or replaces the binary with the free release, opening `update_redirect_url` on click instead.

### Authenticode signing

Official releases are compiled exclusively via GitHub Actions from the public repository (see [SECURITY.md](../SECURITY.md) and **Code signing policy** in [README.md](../README.md)). Current `0.11.x` releases are not yet Authenticode-signed while the repository applies for open-source signing through the **SignPath Foundation**.

On a Windows signing machine or CI runner with the Windows SDK and a trusted code-signing certificate in the current user's certificate store, pass the certificate thumbprint and the issuer's HTTPS RFC 3161 timestamp URL:

```powershell
.\scripts\Empacotar-Windows.ps1 -SigningThumbprint $publisherThumbprint -TimestampUrl $publisherTimestampUrl
```

The script signs and verifies the app before packaging. Inno Setup signs the installer and uninstaller. The script verifies the final Setup before writing its checksum. For external signing flows (such as SignPath Foundation connectors), `-SkipPackage` stages `dist\MithrilZip-v<version>-win-x64` without building the installer yet, and `-SkipBuild` builds the installer and `SHA256SUMS.txt` from the staged payload. When strict Authenticode enforcement is enabled for `0.8.0` via `MITHRILZIP_REQUIRE_AUTHENTICODE=1` and `MITHRILZIP_AUTHENTICODE_PUBLISHER`, the built-in updater validates both a trusted certificate chain (`WinVerifyTrust`) and the publisher subject rather than pinning a static thumbprint. Keep private keys on the signing device or managed signing provider. [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) · [Inno Setup signing](https://jrsoftware.org/inno-setup/documentation/topic_setup_signtool.htm)

### Measure extraction

The benchmark script creates synthetic ZIP and 7z archives, alternates the order of the extractors, and verifies the recovered files outside the timed interval.

```powershell
.\scripts\Measure-Extraction.ps1 -MithrilZip $installedApp -SevenZip $bundledEngine -Runs 3 -Threads 2
```

Pass installed executables in `-NanaZip` and `-WinRAR` to add those tools to the same run. The benchmark measures wall time and peak committed memory on the current disk and test corpus. Memory readings cover the job's processes when Windows grants job assignment. For product-wide performance claims, repeat on representative archives, storage devices, and CPU configurations.

The initial Windows x64 run used a synthetic corpus with 257 files, including a 64 MiB file. The table uses the median time and highest peak commit of three runs per format with two threads requested. Verification hashes were measured outside the timed interval.

| Extractor | ZIP time | ZIP peak commit | 7z time | 7z peak commit |
| --- | ---: | ---: | ---: | ---: |
| MithrilZip 0.4.0 | 259 ms | 5.9 MiB | 262 ms | 53.7 MiB |
| 7-Zip 26.06 | 146 ms | 3.8 MiB | 157 ms | 51.6 MiB |
| NanaZip 7.0 | 157 ms | 4.2 MiB | 161 ms | 52.0 MiB |
| WinRAR 7.23 | 460 ms | 8.1 MiB | 398 ms | 105.0 MiB |

The MithrilZip measurements include archive listing, staged extraction, validation, and publishing. The baseline makes those additional stages measurable. All four tools produced the expected files for both formats.

GitHub Pages serves `docs/index.html` in English from `main` and the `/docs` directory. Portuguese and Spanish have dedicated pages. [GitHub Pages publishing sources](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site)

## Versioning

MithrilZip uses `MAJOR.MINOR.PATCH` with the following convention during initial development. [Semantic Versioning](https://semver.org/)

| Example | When to use it |
| --- | --- |
| `0.3.3` and `0.3.4` | Stability and security fixes, plus improvements to interface, translations, and installation. |
| `0.4.0` | A new core workflow such as creating one archive from multiple Explorer selections or extracting several archives in a batch. |
| `1.0.0` | The first compatibility milestone for Setup, the updater, and documented commands. |

A future test release can use a version such as `0.4.0-beta.1`. The integrated updater follows stable releases. Each published installer keeps its original tag.

## Roadmap

- Integration with the first level of the Windows 11 context menu, using the same batch commands as the Send to shortcuts. [Windows Explorer package integration](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer)
- Sign public Windows releases through a trusted signing identity (SignPath Foundation) in the release workflow.
- External drag-out from archive views on Linux once Wayland `wl_data_device` drag-source support is available in `winit`/`egui`.
