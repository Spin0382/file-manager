# File Manager

A Windows 11 style file manager for Linux, built with Rust and [GPUI-FAST](https://github.com/longbridge/gpui-fast).

## Features

- Windows 11 Explorer shell: tab bar, address bar with breadcrumbs and search, command bar, navigation pane, details list, status bar and context menu.
- Spanish labels, Selawik font (OFL) and Fluent UI System Icons (MIT).
- Light and dark palettes that follow the XFCE theme, with the Windows 11 blue accent.
- Core file operations: open, open with (default app or chooser), rename, new folder, new text document, new CSV document, copy, cut, paste, move, trash via `gio trash` (with manual fallback), restore from trash, empty trash, permanent delete, compress to ZIP or tar.gz, extract all or extract here, and undo (Ctrl+Z) for rename, move, trash and new items.
- Recursive search in the current folder and all subfolders (or only the current folder), with wildcard support (`*.txt`, `f?to`), multiple terms, result locations, loading state, cancellation and Esc to clear.
- View modes: large, medium and small icons, list and details, with sorting and selection working in every mode.
- Properties dialog with recursive folder size and item counts computed in the background, Unix permissions (rwx and octal), owner/group, location, type and modified/created/accessed dates.
- Sidebar with home, XDG folders, trash, root and mounted drives with free space; unmount/eject via `udisksctl` when available.
- Tabs, history, sorting (folders first, natural order), hidden files and file extensions toggles, cut state, copy path, open in new tab and open in terminal.

## Builds

Every build runs in GitHub Actions. The workflow runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo build --release`, then uploads the binary as the `file-manager-linux-x86_64` artifact.

```sh
gh run download --name file-manager-linux-x86_64
chmod +x file-manager-linux-x86_64
./file-manager-linux-x86_64
```

## Rendimiento

Medido en Linux Mint 22.3 (X11, Xfwm4 con compositor, AMD Radeon HD 8570, 2 núcleos) con el binario generado por CI:

| Métrica | En reposo |
| --- | --- |
| RssAnon | 19,2 MB |
| PSS | 44,8 MB |
| VmRSS | 86,8 MB |
| CPU | 0,4 % |
| Hilos | 13 |

`RssAnon` es la memoria privada anónima del proceso; `VmRSS` incluye bibliotecas compartidas como el compilador de shaders de RADV (`libLLVM`, ~45 MB). El proceso carga solo el driver Vulkan de la GPU de arranque.

Para repetir la medición con la app abierta:

```sh
python3 scripts/measure.py <pid> 10
```

## Requirements

- Linux with X11 and a compositor (Xfwm4 compositing is enough) for client-side decorations and rounded corners. Without a compositor the window falls back to server-side decorations and square corners.
- `xdg-open` (or `gio open`) to open files, `gio` to move files to the trash, and `xfconf-query` to detect the XFCE theme.
- `zip`/`unzip` (fallback `7z`) for ZIP archives and `tar` for tar/tar.gz/tar.xz/tar.bz2 archives.
- `xdg-mime`/`gio` to list applications for "Abrir con...".
- `udisksctl` (fallback `umount`) to unmount or eject drives.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Enter` | Open selection |
| `Backspace`, `Alt+Left` | Back |
| `Alt+Right` | Forward |
| `Alt+Up` | Parent folder |
| `F2` | Rename |
| `Delete` | Move to trash |
| `Shift+Delete` | Delete permanently |
| `Ctrl+Shift+N` | New folder |
| `Alt+Enter` | Properties |
| `PageUp`, `PageDown` | Move selection by a page |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | Copy, cut, paste |
| `Ctrl+Z` | Undo last rename, move, trash or new item |
| `Ctrl+A` | Select all |
| `Ctrl+L`, `Alt+D`, `F4` | Edit path |
| `Ctrl+F`, `Ctrl+E`, `F3` | Search in current folder and subfolders |
| `Ctrl+T`, `Ctrl+W` | New tab, close tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next tab, previous tab |
| `Ctrl+1`…`Ctrl+9` | Switch to tab 1…9 |
| `Ctrl+Shift+1`…`5` | Large/medium/small icons, list, details |
| `Ctrl+R`, `F5` | Refresh |
| `Shift+F10` | Context menu for the selection |
| `Left`, `Right` | Move in icon views; parent folder / open folder in list and details |
| `Shift+Arrow` | Extend selection |
| `Escape` | Clear search, selection or close menu/dialog |
| Typing a letter | Start a search |

## Licenses

- Selawik font: SIL Open Font License 1.1, see `assets/fonts/OFL.txt`.
- Fluent UI System Icons: MIT, from `microsoft/fluentui-system-icons`.
