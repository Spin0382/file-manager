# File Manager

A Windows 11 style file manager for Linux, built with Rust and [GPUI-FAST](https://github.com/longbridge/gpui-fast).

## Features

- Windows 11 Explorer shell: tab bar, address bar with Thunar-style breadcrumbs (home icon + user name) and search, navigation pane, details list, status bar with Ordenar/Ver controls and view buttons, and context menu with a quick-action row and hover submenus.
- Spanish labels, Selawik font (OFL) and Fluent UI System Icons (MIT).
- Light and dark palettes that follow the XFCE theme (or a fixed theme from Settings), with the Windows 11 blue accent.
- Core file operations: open, open with (default app or chooser), open in new tab/window/terminal, rename (selects the name without extension), new folder, text, Markdown, CSV, JSON, ZIP and shortcut documents, copy, cut, paste with a conflict dialog (replace, skip or keep both), move, trash via `gio trash` (with manual fallback), restore from trash, empty trash with confirmation, permanent delete with confirmation, compress to ZIP/7z/TAR/TAR.GZ, extract all or extract here, and undo/redo (Ctrl+Z / Ctrl+Y) for rename, move, trash and new items.
- Recursive search in the current folder and all subfolders (or only the current folder), with wildcard support (`*.txt`, `f?to`), multiple terms, result locations, loading state, cancellation, search options menu and Esc to clear.
- View modes: large, medium and small icons, list and details, with status bar buttons, sorting and selection working in every mode. Icon views show cached thumbnails for images; the preview pane shows the selected image. Thumbnails are generated on demand in the background and cached on disk by path, mtime and size, with no polling.
- Settings dialog (`Ctrl+,`): theme (Sistema/Claro/Oscuro), hidden files, file extensions, folders first, default view, sidebar width and collapsed state, and image thumbnails; changes apply immediately and persist in `$XDG_CONFIG_HOME/file-manager/settings.txt`.
- Properties dialog with General and Details tabs, recursive folder size and item counts computed in the background, Unix permissions (rwx and octal), owner/group, location, type, drive capacity and modified/created/accessed dates.
- Sidebar with home, XDG folders, pinned folders, favorites, trash, root and mounted drives; resizable (160–360 px) and collapsible to an icon rail; unmount/eject via `udisksctl` when available.
- Tabs with context menu (close, close others, close to the right, duplicate, open in new window) and reopen closed tab; history menu (F4); back/forward skip folders that no longer exist; sorting by name, modified, created, accessed, type and size with folders-first toggle and Spanish collation; hidden files and file extensions toggles; cut state; copy path; details and preview panes.
- Menus anchored to the button that opens them, clamped to the viewport, with hover submenus that keep the parent menu open and keyboard navigation (arrows, Enter, Esc); Spanish number formatting (`3,78 MB`, `1.234,5 KB`); system clipboard integration; type-ahead selection; single instance with new-tab forwarding and optional CLI path.
- Hover and chrome are isolated in child views so moving the pointer over rows, sidebar or bars only redraws the affected view instead of the whole window.

## Builds

Every build runs in GitHub Actions. Two jobs run in parallel: `check` runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`; `release` runs `cargo build --release` (opt-level 3, thin LTO, one codegen unit, RELR relocations) and uploads the binary as the `file-manager-linux-x86_64` artifact.

```sh
gh run download --name file-manager-linux-x86_64
chmod +x file-manager-linux-x86_64
./file-manager-linux-x86_64 [ruta]
```

If an instance is already running, the new process forwards the path to it and opens a new tab instead of starting a second window.

## Rendimiento

Medido en Linux Mint 22.3 (X11, Xfwm4 con compositor, AMD Radeon HD 8570, 2 núcleos) con el binario generado por CI:

| Métrica | En reposo |
| --- | --- |
| RssAnon | 18,7 MB |
| PSS | 44,8 MB |
| VmRSS | 87,0 MB |
| CPU | 0,8 % |
| Hilos | 14 |
| Binario | 24,6 MB |

`RssAnon` es la memoria privada anónima del proceso; `VmRSS` incluye bibliotecas compartidas como el compilador de shaders de RADV (`libLLVM`, ~45 MB) y el propio binario. El proceso carga solo el driver Vulkan de la GPU de arranque, descarta la capa `VK_LAYER_MESA_device_select` y recorta el heap cada 30 s. El perfil usa opt-level 3 porque baja el CPU de la interfaz; con opt-level `s` el binario queda en ~19,6 MB y el VmRSS en ~83 MB a cambio de ~15 % más de CPU. Para medir el uso activo (entrada sintética en un Xephyr propio, nunca en el escritorio real) están `scripts/bench.sh` y `scripts/hover.py`.

Para repetir la medición con la app abierta:

```sh
python3 scripts/measure.py <pid> 10
```

## Requirements

- Linux with X11 and a compositor (Xfwm4 compositing is enough) for client-side decorations and rounded corners. Without a compositor the window falls back to server-side decorations and square corners.
- `xdg-open` (or `gio open`) to open files, `gio` to move files to the trash, and `xfconf-query` to detect the XFCE theme.
- `zip`/`unzip` (fallback `7z`) for ZIP archives, `7z` for 7z and RAR archives, and `tar` for tar/tar.gz/tar.xz/tar.bz2 archives.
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
| `Ctrl+Shift+C` | Copy as path |
| `Ctrl+Z` | Undo last rename, move, trash or new item |
| `Ctrl+Y`, `Ctrl+Shift+Z` | Redo |
| `Ctrl+D` | Move to trash (or delete permanently in the trash) |
| `Ctrl+A` | Select all |
| `Ctrl+Home`, `Ctrl+End` | Select first/last item |
| `Ctrl+L`, `Alt+D` | Edit path |
| `F4` | Address history |
| `Ctrl+F`, `Ctrl+E`, `F3` | Search in current folder and subfolders |
| `Ctrl+T`, `Ctrl+W` | New tab, close tab |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next tab, previous tab |
| `Ctrl+1`…`Ctrl+9` | Switch to tab 1…9 |
| `Ctrl+Shift+1`…`5` | Large/medium/small icons, list, details |
| `Alt+P`, `Alt+Shift+P` | Toggle preview pane, details pane |
| `Ctrl+,` | Settings |
| `Ctrl+R`, `F5` | Refresh |
| `Shift+F10` | Context menu for the selection |
| `Left`, `Right` | Move in icon views; parent folder / open folder in list and details |
| `Shift+Arrow` | Extend selection |
| `Escape` | Clear search, selection or close menu/dialog |
| Typing a letter | Type-ahead selection (use `Ctrl+F` or the search box to search) |

## Licenses

- Selawik font: SIL Open Font License 1.1, see `assets/fonts/OFL.txt`.
- Fluent UI System Icons: MIT, from `microsoft/fluentui-system-icons`.
