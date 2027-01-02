# Using MithrilZip

[English README](../README.md) · [Português (Brasil)](pt-br.md) · [Español](es.md) · [Benchmarks](benchmarks.md) · [Developer guide](dev.md)

## Install and open an archive

On Windows, install via **WinGet** (`winget install RafaelSannn.MithrilZip`) or download and run the Windows x64 Setup, then open **MithrilZip** from Start (select the Explorer submenu during Setup for right-click integration). On Linux x64, run the universal `zstd`-compressed **AppImage** directly or extract the portable tarball and run `./install.sh` (per-user, no `sudo`, with custom archive format icons and automatic KDE Dolphin menu setup). Double-click a folder inside an archive to browse it, or press `Alt+↑` to go up. [Download for Windows](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) · [All releases &amp; SHA256SUMS.txt](https://github.com/RafaelSannn/MithrilZip/releases)

### Keyboard shortcuts

| Shortcut | In the archive window |
| --- | --- |
| `Ctrl+O` | Open an archive. |
| `Ctrl+N` | Create an archive. |
| `Ctrl+F` | Focus the in-archive recursive search filter. |
| `Ctrl+X` | Cut selected entries inside an editable archive (`.zip`, `.7z`, `.tar`, `.wim`) to move them to another subfolder. |
| `Ctrl+C` | Copy selected entries for internal duplication (`Ctrl+V` inside the archive) and OS paste in File Explorer or your Linux file manager (`wl-copy` / `xclip` / `xsel`). |
| `Ctrl+V` | Paste cut/copied entries into the current archive subfolder, or add files/folders copied from Explorer/Dolphin. |
| `Ctrl+E` | Extract the selection to a folder you choose (also available from the **Extract** toolbar dropdown and right-click submenu). |
| `F2` | Rename the selected file or folder directly inside an editable archive. |
| `Alt+A` | Add files directly into the currently open subfolder inside an editable archive. |
| `Space` / `Ctrl+P` | Toggle the **Quick Preview** side panel for the selected entry (text, code, logs, `.png`/`.jpg`/`.bmp`/`.ico` images, or contextual metadata without writing temp files). |
| `↑` / `↓` | Move selection across entries (live-updates Quick Preview with debounce). |
| `Esc` | Close the Quick Preview panel (or cancel an active task). |
| `Alt+↑` | Browse to the parent folder in the archive. |
| `Delete` | Remove selected entries from an editable archive after confirmation. |

Right-click any entry (or empty area) inside an open archive for the full context menu (**Preview**, **Open in External Application**, **Open With…**, **Rename…**, **Remove from Archive**, **Extract**, **Cut / Copy / Paste**, **Add Files / Folder…**). Read-only formats (`.rar`, `.iso`, `.cab`, `.rpm`, `.deb`, `.dmg`, compressed `.tar.*`, and multi-volume archives) keep write actions visible but disabled with an explanatory tooltip. Click the **Columns** button (or right-click the table header) to toggle optional technical columns (**Compressed**, **Rate %**, **CRC**, **Method**, **Mode**). Archives with a header comment display a collapsible **Comment** panel at the bottom.

The right-side inspector displays which engine opened the archive: **Native Rust** for the `#[forbid(unsafe_code)]` pure-Rust fast-path — parallel `.zip` (magic-byte routing, Zstd-in-ZIP, raw in-archive edits), single-pass `.tar.*` / `.gz` / `.bz2` / `.xz` / `.zst` / `.lz4` / `.br`, benchmark-gated `.7z` (listing, preview, and non-solid extraction), and seek-based `.iso`/`.udf`, `.deb`, and `.cab` (up to **17.99×** faster large `.zip` extraction and **112.44×** faster Quick Preview vs `7zz`) — or **7-Zip** for `.rar`/`.rar5`, `.wim`/`.esd`, `.dmg`, solid/encrypted `.7z`, Quantum/spanned `.cab`, multi-volume, encrypted, or large `.xz`/`.bz2` archives. See [benchmarks](benchmarks.md). Run `mithrilzip --version` (`-V`) or `mithrilzip --help` (`-h`) without starting the GUI.

## Choose an extraction mode

- **Extract here (smart):** Inspects the archive root while ignoring OS metadata junk (`__MACOSX`, `.DS_Store`, `Thumbs.db`, `desktop.ini`). Extracts directly when there is `1` useful root item or `2` loose root files, and creates a named wrapper folder (stripping composite stems like `.tar.gz`, `.tar.zst`, `.part1.rar`, `.7z.001`) when there are `3+` items or `2` items containing a folder.
- **Extract here:** Extracts next to the archive.
- **Extract to a folder:** Always creates a folder based on the archive name.
- **Extract to…:** Prompts for a destination folder.
- **Test integrity:** Verifies the archive or its password without writing output files.

One-click right-click extractions and quick compressions run silently in a compact progress card with live percentage (`0% → 100%`) and ETA without opening the full main window, prompting inline only on password or conflict.

## Interactive Auto-Update (Zero Telemetry)

When enabled, MithrilZip checks the official GitHub Releases API over HTTPS for a newer stable release without downloading anything upfront. When an update is available, a discrete top banner appears with **Update now**:

1. Clicking **Update now** opens a progress modal showing real download percentage (`0% → 100%`, MB transferred) and **Cancel**.
2. Updates are blocked while an archive task is active.
3. The downloaded artifact is strictly verified against the release's `SHA256SUMS.txt` before touching disk.
4. Once verified, MithrilZip applies the update safely and relaunches automatically:
   - **Linux AppImage:** writes a temporary file in the same directory as `$APPIMAGE`, runs `sync_all()` + `chmod 0755`, swaps atomically via `rename`, and relaunches `$APPIMAGE`.
   - **Linux `~/.local/` tarball:** extracts to staging with path-traversal guards, atomically swaps binaries to avoid `ETXTBSY`, and relaunches `~/.local/bin/mithrilzip`.
   - **Windows Setup:** runs the installer silently with `/RELAUNCH` so MithrilZip reopens automatically once updated.
   - Read-only system installs (e.g. `/usr/bin`) are detected before download and cleanly offer the release page instead.

## Customize MithrilZip

- **Settings → Theme:** Follow **System** or choose from 11 built-in themes (Dark, Light, Liquid Glass Dark, Liquid Glass, Dracula, Nord Frost, Catppuccin Mocha, Solarized Dark, Cyberpunk Protanopia Comfort, Arcane Protanopia Comfort, Paul Tol – Muted). See the [theme gallery](../README.md#themes).
- **Settings → Default formats:** Manage per-user file associations without admin rights (`HKCU` / `UserChoice` on Windows, `xdg-mime` / `mimeapps.list` + optional KDE Dolphin service menus on Linux).
- **Quick access sidebar:** Automatically loads OS folders and pinned places (Windows Quick Access, KDE Dolphin `user-places.xbel`, and GTK `bookmarks`).
- **Settings → Performance:** Choose **Automatic**, **Game / background**, or **Turbo** with live CPU/RAM readouts.

## Batch extraction & CLI

Drag several archives into MithrilZip or click **Batch extract**. Automatic and Turbo profiles can extract two archives concurrently when storage (SSD/NVMe), CPU, RAM, and free space allow.

For unattended automation:

```bash
mithrilzip --batch-cli --dest /path/to/output -- archive1.zip archive2.7z
```

Exits with `0` on success, `1` if an archive failed, or `2` if canceled.

## Troubleshoot

- **The Explorer submenu is missing:** Open **Show more options** (`Shift+F10`) on Windows 11, or re-run Setup with Explorer integration enabled.
- **Opening a secondary split volume (`.part2.rar`, `.7z.002`, `.r00`, `.z01`):** Keep all parts in the same folder; MithrilZip automatically redirects to volume 1 when present or reports the exact missing volume name.
- **Generic archive icon:** Re-confirm MithrilZip in **Settings → Default formats** (or OS Default Apps).
- **Uninstall:** On Windows use **Settings → Apps → Installed apps**; on Linux run `./uninstall.sh` from the tarball folder.

## Governance & Licenses

- [GNU GPL-3.0-only](../LICENSE) (from `v0.10.0`; versions up to `v0.9.1` were MIT) · [Trademarks](../TRADEMARKS.md) · [Third-Party Licenses &amp; Notices](../THIRD_PARTY_LICENSES.md) · [Security Policy](../SECURITY.md) · [Contributing](../CONTRIBUTING.md)
