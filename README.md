# File Manager

A Windows 11 style file manager for Linux, built with Rust and [GPUI-FAST](https://github.com/longbridge/gpui-fast).

## Features

- Opens maximized by default (the window is zoomed after mapping so X11 window managers maximize it), with the Windows 11 Explorer shell: Chrome-style tab strip (every open tab stays visible: inactive tabs collapse to icon-only with an overlaid close button, the active tab keeps its title and close button; tab search panel with `Ctrl+Mayús+A`, filter, keyboard navigation and scroll; context menu and reopen closed tab), address bar with Thunar-style breadcrumbs (home icon + user name, collapsing middle crumbs into a clickable "…" menu on long paths so the root and current folder stay visible) and search, navigation pane, details list, Thunar-style status bar (folder and file counts with size in bytes, `«nombre»  |  tamaño  |  tipo` for one selected item without `—` when there is no size, counts with total size for several items, and search result counts) with Ordenar/Ver controls and view buttons, and context menu with a quick-action row and hover submenus that open to the right and flip left when there is no room; keyboard submenu navigation and quick actions, and parent menus stay open while a submenu is active.
- Spanish labels, Selawik font (OFL), Fluent UI System Icons (MIT) and a complete set of 92 colorful format icons (146 including UI icons) covering languages, documents, data/config, media, archives, packages, disks, devices, sockets, FIFOs, executables, scripts by extension or shebang, valid symlinks, symlinks to folders and broken links.
- Light and dark palettes that follow the XFCE theme (or a fixed theme from Settings), with the Windows 11 blue accent.
- Core file operations: open, open with (default app or chooser), run executable files directly (any file with an execute bit opens/runs from the file manager with its folder as working directory, including files made executable with the Permisos checkbox), open in new tab/window/terminal (for files, opens their folder), rename (selects the name without extension; with extensions hidden it shows only the stem and keeps or replaces the original extension as appropriate, supports mouse click/drag selection, caret placement and an I-beam cursor only while editing, uses Selawik-metric text layout: in the icon view the rename box stays inside the cell border, uses the same 12 px size as the label and wraps long names across up to 3 lines like Windows 11 Explorer, while list/details views scroll horizontally keeping the caret visible; arrow-key movement always fills the available width instead of shrinking the visible window near the end, and Ctrl+Left/Right does word navigation), new folder, text, Markdown, CSV, JSON, ZIP and shortcut documents, copy, cut, paste with a conflict dialog (replace, skip or keep both; replacing a folder merges without deleting destination-only contents, and file replacement is staged so a failed copy preserves the destination), symlink-safe copying and extraction (no writing through dangling symlinks, no copying a folder into itself through an alias, and archive extraction never flattens a symlink root), move, trash via `gio trash` (with manual fallback; partial trash operations still record undo pairs and relative `.trashinfo` paths resolve against home), restore from trash, empty trash with confirmation (partial failures keep matching `.trashinfo` files), permanent delete with confirmation, compress to ZIP/7z/TAR/TAR.GZ with symlinks preserved and paths relative to the opened folder, extract all or extract here, and undo/redo (Ctrl+Z / Ctrl+Y) for rename, bulk rename, move, trash and new items. Undo of a new file refuses to delete it if its content was edited; partial undo/redo keeps the remaining actions instead of blocking history. The context menu and the Más menu include multi-selection properties and copy path.
- Search that covers the current folder by default (switch to all subfolders from the always-visible search options menu; the chosen scope is shown in the placeholder and status bar and persists across restarts in settings), with relevance ranking (prefix, word start, substring, including single-character queries), wildcard support (`*.txt`, `f?to`), multiple terms (all must match), result locations, loading state, cancellation and Esc to clear. The search box supports full text editing (caret, selection, word navigation/deletion, Ctrl+A, clipboard), Down/Up move focus into the results so Enter/F2/Delete/Ctrl+C work there, and search results refresh to match disk after rename, delete, paste, drag & drop, undo/redo and other file operations.
- Thunar-style path bar: the path edit supports click and drag text selection (double-click a word, Shift+click extends, Ctrl+A, clipboard) and autocomplete with an inline selected suffix plus a suggestion dropdown. Relative locations resolve from the home folder like Thunar, so typing `.local` goes to `~/.local` from any folder, while absolute paths and `~/` expansion also work. Typing replaces the selected suffix, Tab accepts the suggestion, Down/Up move through suggestions, Enter applies the highlighted suggestion (or the inline text) and navigates, mouse hover highlights and click accepts, and Escape closes the completion before cancelling the edit.
- Thunar features: Select by pattern (`Ctrl+S`) with `*`/`?` wildcards (a pattern without wildcards matches anywhere in the name), case-sensitive and add-to-selection options, live match count and selection in visible order; Bulk rename (`Ctrl+Shift+R` or the context/More menu) with templates `{nombre}`, `{ext}`, `{n}`, `{n:03}`, `{completo}` and `{{`/`}}`, automatic extension preservation, live preview, duplicate/existing-name validation, swap-safe two-phase renames and undo/redo; Templates from the XDG templates folder (`XDG_TEMPLATES_DIR`, `user-dirs.dirs`, `~/Plantillas`, `~/Templates`) via "Nuevo desde plantilla" for files and folders; zoom in/out/reset (`Ctrl++`, `Ctrl+-`, `Ctrl+0`) through 48–160 px steps, persisted in settings and scaling list/details row heights; and Thunar custom actions loaded from `$XDG_CONFIG_HOME/Thunar/uca.xml` (patterns, file types, range, submenus, Spanish/untranslated labels, and `%f %F %u %U %d %D %n %N %%` token expansion executed with `sh -c` in the file's folder).
- Automatic folder refresh: an event-driven inotify watcher (no idle polling, 200 ms debounce) reloads the active folder when files are created, removed or renamed from outside the app, preserving scroll position and the focused row when possible; pending refreshes apply after finishing or cancelling rename/path edit/marquee, inactive tabs check their folder's mtime when you switch to them or close another tab, and F5 reloads metadata explicitly.
- Marquee selection by dragging on empty list space in every view mode (Ctrl/Shift adds to the selection, with real gaps between icon cells, a visible rectangle, selection recomputed in content space so shrinking deselects, persistent off-screen hits during edge auto-scroll) and drag & drop of files and folders onto folder rows, sidebar places, breadcrumbs and tabs: move by default, copy with Ctrl, drop on the trash to delete, with conflict dialog, undo and status messages.
- View modes: large, medium and small icons, list and details, with status bar buttons, sorting and selection working in every mode. Icon, list and details views show cached thumbnails for images, PDFs and AppImages (AppImage icons fall back to embedded PNGs or rasterizing an SVG `.DirIcon` when available); the preview pane shows the selected image. Thumbnails are generated on demand in the background, cached on disk by path, mtime and size with bounded decoding (allocation and dimension limits) and automatic pruning (512 files / 32 MB), and the last 32 decoded thumbnails stay in memory across folders; when returning to a folder, visible thumbnails already on disk are loaded synchronously before painting so icons do not reload or pop, and file type icons stay cached across folders too, with no polling.
- Settings dialog (`Ctrl+,`): theme (Sistema/Claro/Oscuro), hidden files, file extensions, folders first, default view, icon size slider (48–160 px), sidebar width and collapsed state, thumbnails, search scope (Carpeta actual/Todas las subcarpetas), persisted sort key and direction, and a Sistema section with "Explorador de archivos predeterminado" to set this app as the system default file explorer on Linux; changes apply immediately to all open tabs and persist in `$XDG_CONFIG_HOME/file-manager/settings.txt`.
- Single-view Properties dialog with a file icon and name header, sections for Información (name, Thunar/GIO-style Spanish type description distinguishing executables, scripts, valid symlinks, broken links and special files, with `.in`/`.in.in` templates resolved to their real content type such as XML, C source, D-Bus service or Meson instead of a generic template label, full path with copy button and tooltip, size in bytes, folder contents, drive capacity, owner/group), Permisos and Fechas, recursive folder size and item counts computed in the background, and editable Unix permissions: read/write/execute checkboxes for owner, group and others plus the "Permitir que este archivo se ejecute como un programa" checkbox (chmod via `PermissionsExt`), with errors shown in the dialog. Cancelar discards changes, Aplicar saves without closing and Aceptar saves and closes; multi-selection shows aggregated properties.
- Sidebar with home, XDG folders, pinned folders, favorites, trash, root, a Dispositivos section with mounted and unmounted drives and MTP phones (Android), and network shares; resizable (160–360 px) and collapsible to an icon rail; mount and unmount/eject via `gio`/`udisksctl` when available.
- Tabs with context menu (new tab, close tab, close others, close to the right, duplicate, open in new window) and reopen closed tab; tab search panel opens scrolled to the active tab, hover and keyboard highlight stay in sync, and its backdrop leaves the titlebar interactive; global shortcuts (Ctrl+T/W/Tab/Mayús+A, Ctrl+L, Ctrl+F, Ctrl+H, Ctrl+R) keep working while editing the path, renaming, searching or using the panel; history menu (F4) jumps directly to a history entry without duplicating it and works in the Trash; back/forward skip folders that no longer exist and restore the selection and scroll position without reloading; sorting by name, modified, created, accessed, type and size with folders-first toggle and Spanish collation, with the chosen sort key and direction saved in settings and applied to new tabs and restarts; accent- and case-insensitive tab search, file filter and search; hidden files and file extensions toggles; cut state; copy path; details and preview panes.
- Menus anchored to the button that opens them, clamped to the viewport, with hover submenus that open to the left when there is no room on the right and keep the parent menu open, hover highlight cleared when the pointer leaves, press states and tooltips, and keyboard navigation (arrows, Enter, Esc); inline rename uses Selawik metrics, stays inside the icon cell with up to 3 wrapped lines in icon view and a horizontal caret window in list/details; path editing uses the same windowed text and preserves typed text when clicked; Spanish number formatting (`3,78 MB`, `1.234,5 KB`); system clipboard integration (paste reads plain paths, `file://` URIs and the GNOME copied-files text form); Thunar-style quick search/type-ahead selection with a bottom-right popup while typing (accent- and case-insensitive prefix matching, Backspace edits the query, Esc closes it and it hides after 2.6 s of inactivity); single instance with new-tab forwarding and optional CLI path.
- Hover and chrome are isolated in child views so moving the pointer over rows, sidebar or bars only redraws the affected view instead of the whole window. The list is virtualized, hover highlights wait 25 ms and pending hover timers are cancelled on scroll, and open menus occlude the rows behind them.

## Builds

Every build runs in GitHub Actions. `check` runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`; `release` runs `cargo build --release` (opt-level 3, thin LTO, one codegen unit, RELR relocations) and uploads the binary as the `file-manager-linux-x86_64` artifact; `gui-test` runs the release binary under Xvfb with `scripts/ci_gui_test.py` (tabs, tab search panel, automatic refresh, marquee selection, inline rename click-caret editing, zoom persistence, current-folder search scope, select by pattern, bulk rename/undo, quick search, path autocomplete including home-relative paths and shortcuts using an isolated HOME); CI installs zip/unzip/7z/poppler/ghostscript/squashfs-tools/librsvg and archive/thumbnail tests fail instead of silently skipping when a required tool is missing and uploads screenshots and logs as `gui-test-artifacts`.

`Cargo.toml` patches `gpui-fast` 0.1.24 with [Spin0382/gpui-fast-patched](https://github.com/Spin0382/gpui-fast-patched), which guards the dispatch tree and retained prepaint ranges against stale indices after a splice rollback (triggered by fast scrollbar drags).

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
| RssAnon | 19,0 MB |
| PSS | 48,0 MB |
| VmRSS | 88,1 MB |
| CPU | 0,49 % |
| Hilos | 15 |
| Binario | 26,4 MB |

`RssAnon` es la memoria privada anónima del proceso; `VmRSS` incluye bibliotecas compartidas como el compilador de shaders de RADV (`libLLVM`, ~45 MB) y el propio binario. El proceso carga solo el driver Vulkan de la GPU de arranque, descarta la capa `VK_LAYER_MESA_device_select` y recorta el heap cada 30 s. El perfil usa opt-level 3 porque baja el CPU de la interfaz; con opt-level `s` el binario queda en ~19,6 MB y el VmRSS en ~83 MB a cambio de ~15 % más de CPU. En pruebas con entrada sintética en un Xephyr propio (render por software con lavapipe), el CPU de la app durante scroll rápido bajó ~25–28 % y durante barridos rápidos del cursor sobre la lista ~67–85 % respecto a la versión anterior. En la última ronda, con captura del ratón durante el arrastre de la barra y render bajo demanda por fotograma, el CPU del hilo principal por fotograma bajó ~17–19 % en arrastres rápidos y el CPU del hilo principal durante un arrastre moderado de la barra bajó ~17 %. Para medir el uso activo están `scripts/bench.sh` y `scripts/hover.py`.

Para repetir la medición con la app abierta:

```sh
python3 scripts/measure.py <pid> 10
```

## Requirements

- Linux with X11 and a compositor (Xfwm4 compositing is enough) for client-side decorations and rounded corners. Without a compositor the window falls back to server-side decorations and square corners.
- `xdg-open` (or `gio open`) to open files, `gio` to move files to the trash, and `xfconf-query` to detect the XFCE theme.
- `zip`/`unzip` (fallback `7z`) for ZIP archives, `7z` for 7z and RAR archives, and `tar` for tar/tar.gz/tar.xz/tar.bz2 archives.
- `xdg-mime`/`gio` to list applications for "Abrir con...".
- `xdg-mime` to set this app as the default file explorer from Settings (writes `$XDG_DATA_HOME/applications/file-manager.desktop`, registers it for `inode/directory`, and restores the previous default or cleans `$XDG_CONFIG_HOME/mimeapps.list` when disabled).
- `gio` (with `gvfs`) to mount drives and MTP phones, and `udisksctl` (fallback `umount`) to unmount or eject drives.
- Thunar custom actions are read from `$XDG_CONFIG_HOME/Thunar/uca.xml` (usually `~/.config/Thunar/uca.xml`) and run with `sh -c`; templates are read from `$XDG_TEMPLATES_DIR`, `$XDG_CONFIG_HOME/user-dirs.dirs`, `~/Plantillas` or `~/Templates`.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Enter` | Open selection |
| `Backspace`, `Alt+Left` | Back |
| `Alt+Right` | Forward |
| `Alt+Up` | Parent folder |
| `F2` | Rename |
| `Delete` | Move to trash |
| `Mayús+Supr` | Delete permanently |
| `Ctrl+Mayús+N` | New folder |
| `Alt+Enter` | Properties |
| `PageUp`, `PageDown` | Move selection by a page |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | Copy, cut, paste |
| `Ctrl+Mayús+C` | Copy as path |
| `Ctrl+Z` | Undo last rename, move, trash or new item |
| `Ctrl+Y`, `Ctrl+Mayús+Z` | Redo |
| `Ctrl+D` | Move to trash (or delete permanently in the trash) |
| `Ctrl+A`, `Ctrl+Mayús+I` | Select all, invert selection |
| `Ctrl+H` | Show hidden files |
| `Ctrl+Home`, `Ctrl+End` | Select first/last item |
| `Ctrl+L`, `Alt+D` | Edit path |
| `/`, `~` | Edit path starting with `/` or `~` |
| `F9` | Collapse or expand the sidebar |
| `Alt+Home` | Go to the home folder |
| `F4` | Address history |
| `Ctrl+F`, `Ctrl+E`, `F3` | Search in the current folder (switch to all subfolders from the search options menu) |
| `Ctrl+S` | Select by pattern |
| `Ctrl+Shift+R` | Bulk rename selection |
| `Ctrl++`, `Ctrl+-`, `Ctrl+0` | Zoom in, zoom out, reset zoom |
| `Ctrl+N` | New window in the current folder |
| `Ctrl+T`, `Ctrl+W` | New tab, close tab |
| `Ctrl+Mayús+T` | Reopen closed tab |
| `Ctrl+Tab`, `Ctrl+Mayús+Tab`, `Ctrl+PageUp`, `Ctrl+PageDown` | Next tab, previous tab |
| `Ctrl+1`…`Ctrl+9` | Switch to tab 1…9 (9 selects the last tab) |
| `Alt+1`…`Alt+9`, `Alt+0` | Switch to tab 1…9, tab 10 |
| `Ctrl+Mayús+A` | Tab search panel |
| `Ctrl+Mayús+1`…`5` | Large/medium/small icons, list, details |
| `Alt+P`, `Alt+Shift+P` | Toggle preview pane, details pane |
| `Ctrl+,` | Settings |
| `Ctrl+R`, `F5` | Refresh |
| `F11` | Toggle full screen |
| `Shift+F10` | Context menu for the selection |
| `Left`, `Right` | Move in icon views; parent folder / open folder in list and details |
| `Shift+Arrow` | Extend selection |
| `Escape` | Clear search, selection or close menu/dialog |
| Typing a letter | Quick search/type-ahead selection with popup (use `Ctrl+F` or the search box to search) |

## Portapapeles

Copiar y cortar escriben las rutas seleccionadas como texto (una ruta por línea). Pegar acepta rutas planas, URI `file://` con porcentajes decodificados y el formato de texto de GNOME (`copy` o `cut` seguido de URI `file://`), deduplicadas. La capa de plataforma de GPUI-FAST solo expone texto, así que no se lee ni se escribe el destino `x-special/gnome-copied-files`; las aplicaciones que solo publican ese destino no se integran directamente.

## Licenses

- Selawik font: SIL Open Font License 1.1, see `assets/fonts/OFL.txt`.
- Fluent UI System Icons: MIT, from `microsoft/fluentui-system-icons`.
