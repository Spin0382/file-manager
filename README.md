# File Manager

A Windows 11 style file manager for Linux, built with Rust and [GPUI-FAST](https://github.com/longbridge/gpui-fast).

## Features

- Windows 11 Explorer shell: tab bar, address bar with breadcrumbs and search, command bar, navigation pane, details list, status bar and context menu.
- Spanish labels, Selawik font (OFL) and Fluent UI System Icons (MIT).
- Light and dark palettes that follow the XFCE theme, with the Windows 11 blue accent.
- Core file operations: open, rename, new folder, new text document, copy, cut, paste, move, trash via `gio trash`, permanent delete, compress to ZIP and extract ZIP.
- Properties dialog, copy path, empty trash, hidden files and file extensions toggles.
- Tabs, history, sorting, incremental filtering and keyboard shortcuts.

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
- `xdg-open` to open files, `gio` to move files to the trash, and `xfconf-query` to detect the XFCE theme.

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
| `Ctrl+A` | Select all |
| `Ctrl+L` | Edit path |
| `Ctrl+F` | Search in current folder |
| `Ctrl+T`, `Ctrl+W` | New tab, close tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next tab, previous tab |
| `Ctrl+R`, `F5` | Refresh |
| `Escape` | Clear selection or close menu |

## Licenses

- Selawik font: SIL Open Font License 1.1, see `assets/fonts/OFL.txt`.
- Fluent UI System Icons: MIT, from `microsoft/fluentui-system-icons`.
