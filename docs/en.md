# Using MithrilZip

[English README](../README.md) · [Português (Brasil)](pt-br.md) · [Español](es.md) · [Benchmarks](benchmarks.md) · [Developer guide](dev.md)

## Install and open an archive

On Windows, download and run the Windows x64 Setup, then open **MithrilZip** from Start (select the Explorer submenu during Setup for right-click integration). On Linux x64, run the universal `zstd`-compressed **AppImage** directly (with SHA-256-verified atomic self-update when writable) or extract the portable tarball and run `./install.sh` (per-user, no `sudo`, with custom archive format icons and automatic KDE Dolphin menu setup). Double-click a folder inside an archive to browse it. Press `Alt+↑` or use the up arrow to return to the parent folder. [Download for Windows](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) · [All releases (Windows & Linux)](https://github.com/RafaelSannn/MithrilZip/releases)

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
| `Space` / `Ctrl+P` | Toggle the **Quick Preview** side panel for the selected archive entry (text, code, logs, `.png`/`.jpg`/`.bmp`/`.ico` images, or contextual metadata without writing temp files). |
| `↑` / `↓` | Move selection across entries (live-updates Quick Preview with debounce). |
| `Esc` | Close the Quick Preview panel (or cancel an active task). |
| `Alt+↑` | Browse to the parent folder in the archive. |
| `Delete` | Remove selected entries from an editable archive after confirmation. |

Right-click any entry (or empty area) inside an open archive for the full context menu (**Preview**, **Open in External Application**, **Open With…**, **Rename…**, **Remove from Archive**, **Extract**, **Cut / Copy / Paste**, **Add Files / Folder…**). Read-only formats (`.rar`, `.iso`, `.cab`, `.rpm`, `.deb`, `.dmg`, compressed `.tar.*`, and multi-volume archives) keep write actions visible but disabled with an explanatory tooltip. Click the **Columns** button (or right-click the table header) to toggle optional technical columns (**Compressed**, **Rate %**, **CRC**, **Method**, **Mode**). Archives that contain a header comment automatically show a collapsible **Comment** panel at the bottom. The archive inspector also indicates which backend opened the archive (**Native Rust** for the pure-Rust parallel `.zip` and single-pass `.tar`/`.tar.gz`/`.tar.zst`/`.zst` fast-path, or **7-Zip** for `.7z`, `.rar`, `.iso`, multi-volume, encrypted, or exotic-method archives; see [benchmarks](benchmarks.md)). Run `mithrilzip --version` (`-V`) or `mithrilzip --help` (`-h`) from the command line without launching the GUI.

## Customize MithrilZip

Open **Settings → Theme** to follow the operating system or select Light, Dark, Dracula, Nord Frost, Catppuccin Mocha, Solarized Dark, Cyberpunk (Protanopia Comfort), Arcane (Protanopia Comfort), Paul Tol – Muted (Protanopia Comfort), Liquid Glass, or Liquid Glass Dark. The Protanopia Comfort themes pair high-contrast colorblind-safe accents with text and icons to distinguish states. Liquid Glass is a light frosted mint-emerald glass theme, and Liquid Glass Dark is its deep emerald dark counterpart. Both use Windows Acrylic on compatible systems and an opaque gradient when blur is unavailable or Windows high contrast is active.

**Settings → Default formats** lets you check any supported extensions (`.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.xz`, `.zst`, `.iso`, `.cab`, `.wim`, and more) with **Most used**, **Select all**, and **Deselect all**, without admin rights. On Windows it registers per-user HKCU entries, inspects real default statuses (`Default` / `Registered`), and opens Windows **Default apps** when `UserChoice` confirmation is required. On Linux it applies per-user `xdg-mime` / `mimeapps.list` defaults and lets you install or update the KDE Dolphin service menus.

The built-in file browser's **Quick access** sidebar automatically loads your OS standard folders and pinned places—Windows Quick Access pins on Windows, and KDE Dolphin (`user-places.xbel`) and GTK (`bookmarks`) pinned folders on Linux.

**Settings → Performance** offers **Automatic**, **Game / background**, and **Turbo**. The menu shows current system CPU use, the logical processor count, and available RAM. In Game mode, new archive tasks use fewer threads and lower process priority. Turbo can request more threads for supported compression methods while resources are available.

## Choose an extraction mode

- **Extract to…** asks for a destination folder.
- **Extract here** extracts next to the archive.
- **Extract here (smart)** writes directly beside the archive when it has one top-level item. It creates a named folder when there are several.
- **Extract to a folder** creates a folder based on the archive name.
- Use **Test integrity** if you only want to verify the archive or its password.

## Extract several archives

Drag archives into the app or click **Batch extract** and choose an existing destination. Automatic and Turbo can extract two archives concurrently on Windows and Linux when both sources and the destination are on fast storage (SSD/NVMe) and CPU, RAM, and output space allow it. Each archive has separate temporary storage and validation before publishing. **Skip archive** continues the queue when a password is unavailable.

To start the same queue from a script, pass paths after `--`. Omit `--dest` to show the destination picker. Use `--profile auto`, `--profile background`, or `--profile turbo` to override the saved preference for that run. With `--threads`, the queue runs sequentially and treats the value as a per-archive thread ceiling. The report shows elapsed time per item.

```powershell
MithrilZip.exe --extract-batch --dest 'D:\Extracted' --threads 4 -- 'D:\Parts\Photos.zip' 'D:\Parts\Notes.7z'
```

Use **Send to → MithrilZip - Compress to ZIP** or **Compress to 7z** in File Explorer for one-click compression using the selected files. For a split archive, keep its volumes together and open `.001`.

For unattended jobs, run `--batch-cli` with an explicit destination. The command exits with `0` on success, `1` if an archive failed, or `2` if the queue was canceled. Password-protected archives that require input can be retried in the app. The output reports time spent listing, extracting and validating, and publishing each archive in milliseconds.

## Troubleshoot

- **The Explorer submenu is missing.** Open **Show more options** on Windows 11. Run Setup again with the Explorer integration selected if the submenu is absent there.
- **A split archive will not open.** Keep the volumes together and start with the first volume. Use **Test integrity** to check for damaged or missing data.
- **An archive icon is generic.** Check the default app for that extension in **Settings → Apps → Default apps**. Explorer uses the icon from the selected association.
- **The update has not taken effect.** Use **Updates → Check now**. When the app shows **Update ready**, close any open dialogs, finish active file operations and clear any copied MithrilZip selection by copying something else. The app closes after 15 seconds of inactivity to install the update. You can also close the app manually to install it right away.
- **You need to remove the app.** Open **Settings → Apps → Installed apps** and choose **Uninstall** for MithrilZip.

## Credits

- **Engine & Framework:** [7-Zip](https://www.7-zip.org/license.txt) by Igor Pavlov (GNU LGPL / BSD / unRAR), [NanaZip](https://github.com/M2Team/NanaZip) by M2-Team and contributors (MIT, Explorer workflow reference), and [egui / eframe](https://github.com/emilk/egui) by Emil Ernerfeldt (MIT / Apache-2.0).
- **Icons:** [Phosphor Icons](https://github.com/phosphor-icons/core) (MIT) via [egui-phosphor](https://github.com/amPerl/egui-phosphor) (MIT / Apache-2.0).
- **Palettes & Themes:** [Dracula](https://draculatheme.com) (Zeno Rocha & contributors, MIT), [Nord / Nord Frost](https://www.nordtheme.com) (Sven Greb / Arctic Ice Studio, MIT), [Catppuccin Mocha](https://catppuccin.com) (Catppuccin community, MIT), [Solarized Dark](https://ethanschoonover.com/solarized/) (Ethan Schoonover, MIT), and [Paul Tol – Muted](https://sronpersonalpages.nl/~pault/) (Paul Tol, SRON). *Liquid Glass*, *Liquid Glass Dark*, *Cyberpunk (Protanopia Comfort)*, and *Arcane (Protanopia Comfort)* are MithrilZip original/accessibility-adapted palettes.
