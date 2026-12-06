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
| `src/archive.rs` | Archive listing, creation, extraction, editing, integrity checks, and SHA-256 through the 7-Zip CLI. |
| `src/desktop.rs` | The egui interface, dialogs, selection, navigation, and cancellable background work. |
| `src/platform.rs` | Temporary storage and OS integration for opening items or settings. |
| `src/clipboard.rs` | Windows OLE virtual files and extraction on content requests. |
| `src/theme.rs` | Light and dark palettes, system theme detection, and saved appearance. |
| `src/performance.rs` | CPU and memory sampling, engine resource budgets, and eligibility checks for parallel extraction. |
| `src/update.rs` | Stable release detection, URL and checksum validation, and installation after automatic or manual close. |
| `src/i18n.rs` | Language resolution and the stored user preference. |
| `scripts/Menu-Explorer.ps1` | Supported extensions, context-menu commands, and per-user file associations. Run with `-Action Plan` to preview the commands. |
| `scripts/New-ArchiveIcons.ps1` | Generates Windows file-type icons from the original RAR artwork and the format list. |
| `integration/windows/MithrilZip.iss` | The per-user installer, shortcuts, and uninstaller. |
| `integration/linux/mithrilzip-dolphin.desktop` | KDE Dolphin service menu. |
| `tests/archive.rs` | Integration tests using the real CLI and small archive fixtures. |

The app passes separate arguments to 7-Zip and sends passwords through standard input. Selective extraction stages and checks files before copying them to their destination. The official Windows build also includes the 7-Zip licenses and corresponding source archive.

## Linux and Dolphin

Install the complete `7zz` CLI and the platform development packages required by eframe, X11, and Wayland for your distribution. Use `cargo run --locked` for development or `cargo build --release --locked` to build the app. [eframe build notes](https://github.com/emilk/egui/tree/main/crates/eframe)

Once `mithrilzip` is on your `PATH`, install the Dolphin service menu as the current user.

```sh
menu_dir="${XDG_DATA_HOME:-$HOME/.local/share}/kio/servicemenus"
install -d "$menu_dir"
install -m 755 integration/linux/mithrilzip-dolphin.desktop "$menu_dir/mithrilzip-dolphin.desktop"
```

Dolphin can require executable permissions on the service file. The selective paste workflow uses the Windows file clipboard. [Dolphin service menu guide](https://develop.kde.org/docs/apps/dolphin/service-menus/)

## Language selection

The app supports English, Brazilian Portuguese, and Spanish. Starting with 0.3.4, it chooses the language from the first available source in this order.

1. A supported `MITHRILZIP_LANG` override, such as `pt-BR`, `en`, or `es`.
2. A choice saved through the language selector. Choose **System language** to clear the saved choice.
3. The current Windows user's preferred display languages. A Linux build reads the message locale from `LC_ALL`, `LC_MESSAGES`, or `LANG`.
4. English.

The app maps regional variants to their supported language. For example, `es-MX` selects Spanish and `pt-PT` selects Brazilian Portuguese. The operating system chooses the language of native dialogs. Diagnostics provided by 7-Zip may appear in English. [Windows display language API](https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getuserpreferreduilanguages)

Windows uses the file icon from the selected default association. If an upgrade keeps the old generic MithrilZip association for an extension, select MithrilZip again under **Settings → Apps → Default apps** to use the new icon. [Windows file associations](https://learn.microsoft.com/en-us/windows/win32/shell/fa-file-types)

## Validate and publish

Open **Actions → Release Windows → Run workflow**. Leave the tag field blank to audit, test, and package the selected branch in a Windows VM. GitHub Actions keeps the resulting installer as a run artifact for testing.

To publish, update `Cargo.toml` and `Cargo.lock` to the same stable version and push a matching tag such as `v0.3.4`. An existing release tag can also be supplied through **Run workflow**. The workflow audits Rust dependencies, runs the tests, installs the package in a test directory, checks Explorer associations and file icons, and starts the bundled 7-Zip. After those checks pass, the publish job uploads the installer and checksum. [GitHub release CLI](https://cli.github.com/manual/gh_release_create)

The updater verifies HTTPS downloads using the digest in the official release metadata. It launches the installer before closing the app after 15 seconds of inactivity. Setup waits for the app process to exit before replacing the executable.

### Authenticode signing

Official releases are compiled exclusively via GitHub Actions from the public repository (see [SECURITY.md](../SECURITY.md) and the **Code Signing & Build Integrity Policy** in [README.md](../README.md)). Current `0.6.x` releases are not yet Authenticode-signed while the repository prepares for open-source signing through the **SignPath Foundation**.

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
- Sign public releases through a trusted signing identity in the release workflow.
- Official Linux packages and automated testing for Linux desktop integration.
