# Using MithrilZip

[English README](../README.md) · [Português (Brasil)](pt-br.md) · [Español](es.md) · [Developer guide](dev.md)

## Install and open an archive

Download and run the Windows x64 Setup, then open **MithrilZip** from Start. Select the Explorer submenu during Setup if you want right-click integration. Double-click a folder inside an archive to browse it. Press `Alt+↑` or use the up arrow to return to the parent folder. [Download for Windows](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe)

### Keyboard shortcuts

| Shortcut | In the archive window |
| --- | --- |
| `Ctrl+O` | Open an archive. |
| `Ctrl+N` | Create an archive. |
| `Ctrl+C` | Prepare the selection for File Explorer. Paste in the destination with `Ctrl+V`. |
| `Ctrl+E` | Extract the selection to a folder you choose. |
| `Alt+↑` | Browse to the parent folder in the archive. |
| `Delete` | Remove selected entries from an editable archive after confirmation. |

## Choose an extraction mode

- **Extract to…** asks for a destination folder.
- **Extract here** extracts next to the archive.
- **Extract here (smart)** writes directly beside the archive when it has one top-level item. It creates a named folder when there are several.
- **Extract to a folder** creates a folder based on the archive name.
- Use **Test integrity** if you only want to verify the archive or its password.

## Troubleshoot

- **The Explorer submenu is missing.** Open **Show more options** on Windows 11. Run Setup again with the Explorer integration selected if the submenu is absent there.
- **A split archive will not open.** Keep the volumes together and start with the first volume. Use **Test integrity** to check for damaged or missing data.
- **An archive icon is generic.** Check the default app for that extension in **Settings → Apps → Default apps**. Explorer uses the icon from the selected association.
- **The update has not taken effect.** Use **Updates → Check now**. When the app shows **Update ready**, wait for any file operation to finish and close all MithrilZip windows.
- **You need to remove the app.** Open **Settings → Apps → Installed apps** and choose **Uninstall** for MithrilZip.
