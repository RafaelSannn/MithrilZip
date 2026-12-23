<p align="center"><img src="docs/media/mithrilzip.png" width="76" height="76" alt="MithrilZip icon"></p>

# MithrilZip

MithrilZip is a Rust archive manager for Windows and Linux. Open an archive, select the files you need, and paste them straight into File Explorer or your Linux file manager.

[Project website](https://rafaelsannn.github.io/MithrilZip/) · [User guide](docs/en.md) · [Português (Brasil)](docs/pt-br.md) · [Español](docs/es.md) · [Benchmarks](docs/benchmarks.md) · [Build and contribute](docs/dev.md) · [Support on Ko-fi](https://ko-fi.com/rafaelsannn)

## Download for Windows

[Download MithrilZip for Windows x64](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) · [Release notes and SHA-256 checksums](https://github.com/RafaelSannn/MithrilZip/releases)

Run Setup and open **MithrilZip** from Start. Setup installs for the current user, includes 7-Zip, and offers optional Explorer integration and a desktop shortcut. To remove the app, open **Settings → Apps → Installed apps**.

The installed app checks GitHub for a newer stable release when it opens. After verifying the download's SHA-256 checksum, it closes and installs the update after 15 seconds of inactivity. It waits for file operations to finish and for any copied archive selection to leave the clipboard. Use **Updates → Check now** to check again or turn off **Close and update automatically**.

## Quick start

1. Click **Open archive**, press `Ctrl+O`, or drag an archive into the window.
2. Select the files or folders you need and press `Ctrl+C`. Wait for the status bar to confirm the copy.
3. Keep MithrilZip open, navigate to the destination in File Explorer, and press `Ctrl+V`.

![MithrilZip in English with a file selected in a sample 7z archive](docs/media/app-en.jpg)

![MithrilZip built-in file browser in Liquid Glass Dark](docs/media/browser-en.jpg)

MithrilZip starts extracting the selection when you paste. For longer extractions, a progress window shows the percentage and offers **Cancel**. File Explorer then writes the files to the destination and handles name conflicts. A selected folder keeps its internal structure.

| Task | Where to find it |
| --- | --- |
| Browse an archive | Double-click a folder. Use the up arrow or `Alt+↑` to go up. Type into the filter above the list. |
| Quick Preview & Inspector | Select a file inside an open archive and press `Space` or `Ctrl+P` (or click **Preview**) to inspect text, code, logs, images (`.png`, `.jpg`, `.bmp`, `.ico`), or contextual item/folder metadata without extracting to disk. Navigate with `↑` / `↓` and close with `Space` or `Esc`. |
| Extract | Use the **Extract** dropdown (**Smart extract**, **Extract here**, **Extract to…**, **Extract selection** `Ctrl+E`). **Open folder** becomes available after extraction. |
| Compress | Choose **Create archive** or press `Ctrl+N`. Select files, folders, a format, and a destination. |
| Edit a ZIP, 7z, TAR, or WIM | Right-click inside an open archive (or use the toolbar/shortcuts) to **Rename** (`F2`), **Cut** (`Ctrl+X`), **Copy** (`Ctrl+C`), **Paste** (`Ctrl+V`, internal move/duplicate or paste from Explorer/Dolphin), **Add files/folder** (`Alt+A`) into the current subfolder, **Open in External App / Open With…**, or **Remove** (`Del`). Read-only formats (`.rar`, `.iso`, multi-volume) clearly disable write actions with tooltips. |
| Technical columns & Comment | Click the **Columns** button or right-click the table header to toggle **Compressed**, **Rate %**, **CRC**, **Method**, and **Mode**. Archives with a header comment display a collapsible **Comment** bar at the bottom. |
| CLI version & help | Run `mithrilzip --version` (`-V`) or `mithrilzip --help` (`-h`) without starting the GUI. |
| Verify an archive | Choose **Test integrity** in the app or the Explorer submenu. Use **SHA-256** in Explorer to calculate a checksum. |
| Change language | Choose English, Brazilian Portuguese, or Spanish in the top bar. |
| Change appearance | Open **Settings → Theme** for Solarized Dark, the two Liquid Glass themes, Cyberpunk, Arcane, and Paul Tol – Muted (Protanopia Comfort). |
| Default formats | Open **Settings → Default formats** to manage per-user file associations on Windows (`HKCU` / `UserChoice`) and Linux (`xdg-mime` / `mimeapps.list` + optional KDE Dolphin service menus). |
| See credits | Open **About** in the top bar. |

## File Explorer integration

Select **Add the MithrilZip submenu to Explorer** in Setup. On Windows 11, right-click an archive and choose **Show more options** or press `Shift+F10`. The submenu provides **Open archive**, **Test integrity**, **SHA-256**, and extraction commands. **Extract here (smart)** extracts a single top-level item directly and creates a named folder for an archive with several top-level items.

**Compress with MithrilZip…** appears separately for files and folders. **Open with** lets you open supported files or choose MithrilZip as the default for a format. Explorer uses MithrilZip file-type icons when it uses its association. [Windows file associations](https://learn.microsoft.com/en-us/windows/win32/shell/fa-file-types)

![MithrilZip Default formats and file associations dialog](docs/media/associations-en.jpg)

## Batch extraction and advanced options in 0.4.0

- Drag several archives into MithrilZip or click **Batch extract**. Choose the destination once. Each archive goes into a separate folder, with numbered names for collisions. The queue continues after individual failures and reports the result of each archive.
- In Explorer, select several archive files and use **Show more options → Send to → MithrilZip - Batch extract**. The same menu offers quick ZIP and 7z creation for selected files and folders.
- In **Create archive → Advanced options**, reuse compression settings, choose solid mode for 7z, split ZIP or 7z into volumes, and test a new archive before publishing it to the destination. Split volumes are kept together in a `.volumes` folder. Open the `.001` file first.
- In the **SHA-256** dialog, paste an expected digest or open a checksum file to verify the archive.

![MithrilZip showing a completed batch with a sample ZIP and 7z](docs/media/batch-en.jpg)

## Formats and passwords

- **Hybrid Engine (0.9.0):** Single-volume `.zip` archives and `.tar` / `.tar.gz` / `.tgz` / `.tar.zst` / `.tzst` / `.zst` streams run on a pure-Rust, zero-`unsafe` fast-path (`rayon` + `flate2`/`zlib-rs` + `crc32fast` + `tar` + `zstd`) for instant Central Directory listing, lock-free parallel extraction, and zero-spawn Quick Preview — with invisible automatic fallback to bundled `7zz`/`7z` for encrypted ZIPs, exotic methods (`LZMA`, `Deflate64`, `PPMd`), split volumes, `.7z`, `.rar`, `.iso`, and all in-archive mutations. See [reproducible benchmarks](docs/benchmarks.md).
- **Create:** ZIP, 7z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, and WIM.
- **Open, test, and extract:** ZIP/ZIPX, 7z, RAR/RAR5, TAR and compressed TAR variants, GZIP, BZIP2, XZ, Zstandard, CAB, ISO, WIM, and other formats supported by 7-Zip. Keep all parts of a split archive together and open the first volume.
- **Encrypt:** ZIP and 7z support password protection. 7z also supports encrypted file names. Use printable ASCII for passwords when creating a ZIP.
- **Extraction and conflicts:** The app checks the output in a temporary directory and refuses links and other special entries. Choose a new extraction destination if a conflict is reported. [7-Zip formats](https://www.7-zip.org/)

## Languages and Linux

Setup offers English, Brazilian Portuguese, and Spanish. Starting with 0.3.4, the app can follow the **System language** or use the language selected in its top bar. Both the Windows installer and the Linux `install.sh` package include custom icons for each supported archive format family. [Build and development guide](docs/dev.md)

![Preview of the RAR, ZIP, 7Z, TAR, ISO, CAB, and VHDX file icons](docs/media/format-icons-preview.png)

## Download for Linux (x64)

Official Linux x64 builds bundle the static 7-Zip engine (`engine/7zz`), are built on Ubuntu 22.04 (`glibc >= 2.35`, `OpenSSL 3`), and support Wayland/X11 clipboard copy-paste (`wl-copy` / `xclip` / `xsel`), FreeDesktop Trash, XDG Portal theme and accent detection, SSD/NVMe detection, Quick Access pinned folders from KDE Dolphin (`user-places.xbel`) and GTK (`bookmarks`), custom archive format MIME icons, per-user file associations (`xdg-mime`, no `sudo` required), and KDE Dolphin context-menu integration. Download from [GitHub Releases](https://github.com/RafaelSannn/MithrilZip/releases) and verify against `SHA256SUMS.txt`:

- **AppImage (universal, `zstd`-compressed, atomic auto-update):**
  ```bash
  chmod +x MithrilZip-*-linux-x64.AppImage
  ./MithrilZip-*-linux-x64.AppImage
  ```
  When run from a writable `.AppImage`, the optional built-in updater verifies SHA-256 checksums, writes to a temporary file in the same directory, swaps the AppImage atomically, and offers **Restart now**. Non-AppImage or read-only installs fall back cleanly to a release-page notice.
- **Portable tarball + per-user install (no `sudo`):**
  ```bash
  tar -xzf MithrilZip-*-linux-x64.tar.gz
  cd MithrilZip-*-linux-x64
  ./install.sh          # installs app + format icons, and auto-installs KDE Dolphin menus when KDE/Dolphin is detected
                        # flags: --dolphin (force Dolphin menus), --no-mime-icons (keep system theme archive icons)
  ```
  Run `./uninstall.sh` from the extracted folder to remove MithrilZip, its icons, MIME overrides, and Dolphin menus from `~/.local` without deleting your preferences.

[Linux build and integration instructions](docs/dev.md#linux-and-dolphin)

## Code signing policy

Official Windows releases are built exclusively from this public repository through GitHub Actions (`.github/workflows/release.yml`), without manually uploaded local binaries.

- **Signing status:** Applying for free open-source code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Current `0.6.x` releases are not yet Authenticode-signed; once approved, signing will run directly inside the GitHub Actions release workflow and strict publisher-subject verification in the updater is scheduled for activation in `0.8.0`.
- **Roles:** Repository owner (`RafaelSannn`) acts as Committer, Reviewer, and Approver for official releases.
- **Privacy policy:** MithrilZip does not collect telemetry, analytics, or personal data, and does not transfer user files over the network. The only network activity is the optional built-in updater, which queries the official GitHub Releases API over HTTPS to check for newer stable versions and verifies downloaded installers via SHA-256 before installation.

See [SECURITY.md](SECURITY.md) for vulnerability reporting and build integrity details. MithrilZip source code is licensed under the [MIT License](LICENSE); third-party components bundled in official packages keep their respective upstream licenses listed below.

## Credits

RafaelSannn maintains MithrilZip as an independent project. The Rust interface and file-type artwork were developed for this app. [Maintainer profile](https://github.com/RafaelSannn)

### Engine & Framework

- **7-Zip by Igor Pavlov.** MithrilZip runs 7-Zip as a separate process. The installer ships the official binaries, corresponding source archive `engine/7z2606-src.7z`, and the notices `engine/License.txt` and `engine/copying.txt` (GNU LGPL, BSD components, and Alexander Roshal’s unRAR restriction). [7-Zip license](https://www.7-zip.org/license.txt) · [7-Zip 26.06 source](https://github.com/ip7z/7zip/releases/tag/26.06)
- **NanaZip by M2-Team and contributors** (MIT). Reference for Explorer workflows such as smart extraction. [NanaZip repository](https://github.com/M2Team/NanaZip) · [NanaZip license](https://github.com/M2Team/NanaZip/blob/main/License.md)
- **egui & eframe by Emil Ernerfeldt** (MIT / Apache-2.0). Immediate-mode Rust GUI framework powering the desktop interface. [egui repository](https://github.com/emilk/egui)

### Icons

- **Phosphor Icons** (MIT) integrated via **egui-phosphor** (MIT / Apache-2.0). [Phosphor Icons](https://github.com/phosphor-icons/core) · [egui-phosphor](https://github.com/amPerl/egui-phosphor)

### Palettes & Themes

- **Dracula:** Zeno Rocha & Dracula Theme contributors (MIT). [draculatheme.com](https://draculatheme.com)
- **Nord (Nord Frost):** Sven Greb / Arctic Ice Studio (MIT). [nordtheme.com](https://www.nordtheme.com)
- **Catppuccin (Catppuccin Mocha):** Catppuccin community (MIT). [catppuccin.com](https://catppuccin.com)
- **Solarized (Solarized Dark):** Ethan Schoonover (MIT). [ethanschoonover.com/solarized](https://ethanschoonover.com/solarized/)
- **Paul Tol – Muted:** Paul Tol (SRON) — colorblind-safe qualitative palettes. [sronpersonalpages.nl/~pault](https://sronpersonalpages.nl/~pault/)
- **Project originals & accessibility-adapted palettes:** *Liquid Glass* (light mint-emerald crystal glass), *Liquid Glass Dark* (deep emerald dark glass), *Cyberpunk (Protanopia Comfort)*, and *Arcane (Protanopia Comfort)* were created/adapted specifically for MithrilZip.
