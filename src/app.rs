use crate::fs::{self, Entry, SortKey};
use crate::ops;
use crate::places::{self, Place};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct Tab {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    pub visible: Vec<usize>,
    pub selected: HashSet<PathBuf>,
    pub anchor: Option<usize>,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub filter: String,
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub history: Vec<PathBuf>,
    pub history_pos: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub request: u64,
    pub scroll: ScrollHandle,
}

impl Tab {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path: path.clone(),
            entries: Vec::new(),
            visible: Vec::new(),
            selected: HashSet::new(),
            anchor: None,
            sort_key: SortKey::Name,
            sort_asc: true,
            filter: String::new(),
            show_hidden: false,
            show_extensions: true,
            history: vec![path],
            history_pos: 0,
            loading: true,
            error: None,
            request: 0,
            scroll: ScrollHandle::new(),
        }
    }

    fn selected_visible_index(&self) -> Option<usize> {
        self.visible
            .iter()
            .position(|&i| self.selected.contains(&self.entries[i].path))
    }
}

pub const ROW_HEIGHT: f32 = 28.0;

fn scroll_to_row(tab: &mut Tab, ix: usize) {
    let viewport = f32::from(tab.scroll.bounds().size.height);
    if viewport <= 0.0 {
        return;
    }
    let offset = -f32::from(tab.scroll.offset().y);
    let top = ix as f32 * ROW_HEIGHT;
    let bottom = top + ROW_HEIGHT;
    let target = if top < offset {
        top
    } else if bottom > offset + viewport {
        bottom - viewport
    } else {
        return;
    };
    tab.scroll.set_offset(point(px(0.), px(-target.max(0.0))));
}

#[derive(Clone)]
pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

pub struct RenameState {
    pub path: PathBuf,
    pub text: String,
}

pub struct PathEdit {
    pub text: String,
}

pub struct PropertiesState {
    pub name: String,
    pub kind: &'static str,
    pub location: String,
    pub size: Option<u64>,
    pub modified: Option<std::time::SystemTime>,
}

#[derive(Clone)]
pub enum MenuAction {
    Open(PathBuf),
    Cut,
    Copy,
    Paste,
    Rename,
    Share,
    Delete,
    DeletePermanent,
    NewFolder,
    NewFile,
    Compress,
    Extract(PathBuf),
    Properties(PathBuf),
    SelectAll,
    SelectNone,
    InvertSelection,
    Refresh,
    ToggleHidden,
    ToggleExtensions,
    EmptyTrash,
    SetSort(SortKey, bool),
    CopyPath(PathBuf),
    NewTab,
    CloseTab,
    Noop,
}

pub struct MenuItem {
    pub label: String,
    pub icon: Option<&'static str>,
    pub shortcut: Option<&'static str>,
    pub action: MenuAction,
    pub enabled: bool,
    pub checked: bool,
    pub separator_before: bool,
}

#[derive(Clone, Copy)]
pub struct MenuAnchor {
    pub left: Pixels,
    pub right: Pixels,
    pub bottom: Pixels,
    pub align_right: bool,
}

pub(crate) fn is_quick_action(action: &MenuAction) -> bool {
    matches!(
        action,
        MenuAction::Cut
            | MenuAction::Copy
            | MenuAction::Rename
            | MenuAction::Share
            | MenuAction::Delete
    )
}

pub struct Menu {
    pub pos: Point<Pixels>,
    pub anchor: Option<MenuAnchor>,
    pub items: Vec<MenuItem>,
    pub highlight: Option<usize>,
}

pub struct FileManagerApp {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub palette: Palette,
    pub composited: bool,
    pub clipboard: Option<Clipboard>,
    pub rename: Option<RenameState>,
    pub path_edit: Option<PathEdit>,
    pub search_active: bool,
    pub menu: Option<Menu>,
    pub properties: Option<PropertiesState>,
    pub status: Option<String>,
    pub focus_handle: FocusHandle,
    pub places: Vec<Place>,
    next_request: u64,
}

fn compositor_running() -> bool {
    use x11rb::protocol::xproto::ConnectionExt;
    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return false;
    };
    let atom_name = format!("_NET_WM_CM_S{screen_num}");
    let Ok(cookie) = conn.intern_atom(false, atom_name.as_bytes()) else {
        return false;
    };
    let Ok(reply) = cookie.reply() else {
        return false;
    };
    let Ok(owner) = conn.get_selection_owner(reply.atom).map(|c| c.reply()) else {
        return false;
    };
    owner.map(|r| r.owner != x11rb::NONE).unwrap_or(false)
}

pub fn init(cx: &mut App) {
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/selawk.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/selawksb.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/selawkb.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("no se pudieron cargar las fuentes: {error}");
    }
    let composited = compositor_running();
    let bounds = Bounds::centered(None, size(px(1200.), px(720.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Explorador de archivos".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_decorations: Some(if composited {
                WindowDecorations::Client
            } else {
                WindowDecorations::Server
            }),
            window_background: if composited {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            },
            app_id: Some("file-manager".into()),
            window_min_size: Some(size(px(640.), px(420.))),
            ..Default::default()
        },
        |window, cx| {
            let app = cx.new(FileManagerApp::new);
            let handle = app.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
            app
        },
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

impl FileManagerApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mode = theme::detect_mode();
        let palette = Palette::for_mode(mode);
        let home = places::home_dir();
        let focus_handle = cx.focus_handle();
        let mut app = Self {
            tabs: vec![Tab::new(home)],
            active: 0,
            palette,
            composited: compositor_running(),
            clipboard: None,
            rename: None,
            path_edit: None,
            search_active: false,
            menu: None,
            properties: None,
            status: None,
            focus_handle,
            places: places::places(),
            next_request: 0,
        };
        app.load_tab(0, cx);
        app
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub(crate) fn rebuild_visible(&mut self, tab_ix: usize) {
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        tab.visible = fs::visible_indices(&tab.entries, &tab.filter, tab.show_hidden);
        if let Some(anchor) = tab.anchor
            && anchor >= tab.visible.len()
        {
            tab.anchor = None;
        }
    }

    pub(crate) fn load_tab(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        let path = tab.path.clone();
        tab.loading = true;
        tab.error = None;
        self.next_request += 1;
        let request = self.next_request;
        tab.request = request;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { fs::list_dir(&path) })
                .await;
            this.update(cx, |app, cx| {
                let Some(tab) = app.tabs.get_mut(tab_ix) else {
                    return;
                };
                if tab.request != request {
                    return;
                }
                tab.loading = false;
                match result {
                    Ok(mut entries) => {
                        fs::sort_entries(&mut entries, tab.sort_key, tab.sort_asc);
                        tab.entries = entries;
                        tab.error = None;
                        app.rebuild_visible(tab_ix);
                    }
                    Err(error) => {
                        tab.entries.clear();
                        tab.visible.clear();
                        tab.error = Some(error);
                    }
                }
                unsafe {
                    libc::malloc_trim(0);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn reload_active(&mut self, cx: &mut Context<Self>) {
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        let text = rename.text.trim().to_string();
        let original = rename
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if text.is_empty() || text == original {
            return;
        }
        match ops::rename(&rename.path, &text) {
            Ok(new_path) => {
                self.status = Some("Renombrado".into());
                if new_path.parent() == Some(self.tab().path.as_path()) {
                    let tab = self.tab_mut();
                    tab.selected.clear();
                    tab.selected.insert(new_path);
                    self.reload_active(cx);
                }
            }
            Err(error) => {
                self.status = Some(error);
            }
        }
    }

    pub(crate) fn navigate_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if path.is_file() {
            if let Err(error) = ops::open_with_default(&path) {
                self.status = Some(error);
            }
            cx.notify();
            return;
        }
        if !path.is_dir() {
            self.status = Some(format!("No se encontró: {}", path.display()));
            cx.notify();
            return;
        }
        let tab = self.tab_mut();
        tab.path = path.clone();
        tab.filter.clear();
        tab.selected.clear();
        tab.anchor = None;
        tab.error = None;
        tab.history.truncate(tab.history_pos + 1);
        if tab.history.last() != Some(&path) {
            tab.history.push(path);
            tab.history_pos = tab.history.len() - 1;
        }
        self.search_active = false;
        self.path_edit = None;
        self.menu = None;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        if tab.history_pos == 0 {
            return;
        }
        tab.history_pos -= 1;
        tab.path = tab.history[tab.history_pos].clone();
        tab.filter.clear();
        tab.selected.clear();
        tab.anchor = None;
        tab.error = None;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn go_forward(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        if tab.history_pos + 1 >= tab.history.len() {
            return;
        }
        tab.history_pos += 1;
        tab.path = tab.history[tab.history_pos].clone();
        tab.filter.clear();
        tab.selected.clear();
        tab.anchor = None;
        tab.error = None;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn go_up(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.tab().path.parent().map(Path::to_path_buf) else {
            return;
        };
        self.navigate_to(parent, cx);
    }

    pub(crate) fn open_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        if path.is_dir() {
            self.navigate_to(path.to_path_buf(), cx);
        } else {
            match ops::open_with_default(path) {
                Ok(()) => {}
                Err(error) => {
                    self.status = Some(error);
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn open_selected(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab();
        let Some(&ix) = tab
            .visible
            .iter()
            .find(|&&i| tab.selected.contains(&tab.entries[i].path))
        else {
            return;
        };
        let path = tab.entries[ix].path.clone();
        self.open_path(&path, cx);
    }

    pub(crate) fn selected_paths(&self) -> Vec<PathBuf> {
        let tab = self.tab();
        tab.visible
            .iter()
            .filter_map(|&i| {
                let entry = &tab.entries[i];
                if tab.selected.contains(&entry.path) {
                    Some(entry.path.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    pub(crate) fn begin_rename(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.len() != 1 {
            return;
        }
        let path = paths[0].clone();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        self.rename = Some(RenameState { path, text: name });
        self.menu = None;
        self.search_active = false;
        self.path_edit = None;
        cx.notify();
    }

    pub(crate) fn new_folder(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let dir = self.tab().path.clone();
        match ops::new_folder(&dir) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Nueva carpeta")
                    .to_string();
                self.rename = Some(RenameState { path, text: name });
                self.status = Some("Carpeta creada".into());
                let active = self.active;
                self.load_tab(active, cx);
            }
            Err(error) => {
                self.status = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn new_file(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let dir = self.tab().path.clone();
        match ops::new_text_file(&dir) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Nuevo documento de texto.txt")
                    .to_string();
                self.rename = Some(RenameState { path, text: name });
                self.status = Some("Documento creado".into());
                let active = self.active;
                self.load_tab(active, cx);
            }
            Err(error) => {
                self.status = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn compress_selection(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let dir = self.tab().path.clone();
        self.status = Some("Comprimiendo…".into());
        self.menu = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { ops::compress_zip(&dir, &paths) })
                .await;
            this.update(cx, |app, cx| {
                app.status = Some(match result {
                    Ok(path) => format!(
                        "{} creado",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("ZIP")
                    ),
                    Err(error) => format!("Error: {error}"),
                });
                let active = app.active;
                app.load_tab(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn extract_selection(&mut self, archive: PathBuf, cx: &mut Context<Self>) {
        self.status = Some("Extrayendo…".into());
        self.menu = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { ops::extract_zip(&archive) })
                .await;
            this.update(cx, |app, cx| {
                app.status = Some(match result {
                    Ok(path) => format!(
                        "Extraído en {}",
                        path.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("carpeta")
                    ),
                    Err(error) => format!("Error: {error}"),
                });
                let active = app.active;
                app.load_tab(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn open_properties(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let meta = std::fs::metadata(&path).ok();
        let is_dir = path.is_dir();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let location = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.properties = Some(PropertiesState {
            name,
            kind: fs::type_label_for(is_dir, &ext),
            location,
            size: if is_dir {
                None
            } else {
                meta.as_ref().map(|m| m.len())
            },
            modified: meta.and_then(|m| m.modified().ok()),
        });
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn delete_selection_permanent(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        self.status = Some("Eliminando…".into());
        self.menu = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    for path in &paths {
                        ops::remove_path(path)?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            this.update(cx, |app, cx| {
                app.status = Some(match result {
                    Ok(()) => format!(
                        "{n} {} eliminado{}",
                        if n == 1 { "elemento" } else { "elementos" },
                        if n == 1 { "" } else { "s" }
                    ),
                    Err(error) => format!("Error: {error}"),
                });
                let active = app.active;
                app.load_tab(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn select_none(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        tab.selected.clear();
        tab.anchor = None;
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn invert_selection(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        let visible: Vec<PathBuf> = tab
            .visible
            .iter()
            .map(|&i| tab.entries[i].path.clone())
            .collect();
        let mut selected = HashSet::new();
        for path in visible {
            if !tab.selected.contains(&path) {
                selected.insert(path);
            }
        }
        tab.selected = selected;
        tab.anchor = None;
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn toggle_extensions(&mut self, cx: &mut Context<Self>) {
        let show = !self.tab().show_extensions;
        self.tab_mut().show_extensions = show;
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn empty_trash(&mut self, cx: &mut Context<Self>) {
        self.status = Some("Vaciando papelera…".into());
        self.menu = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { ops::empty_trash() }).await;
            this.update(cx, |app, cx| {
                app.status = Some(match result {
                    Ok(()) => "Papelera vaciada".into(),
                    Err(error) => format!("Error: {error}"),
                });
                let active = app.active;
                app.load_tab(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn copy_selection(&mut self, cut: bool, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        self.clipboard = Some(Clipboard { paths, cut });
        self.status = Some(format!(
            "{n} {} {}",
            if n == 1 { "elemento" } else { "elementos" },
            if cut { "cortado" } else { "copiado" }
        ));
        cx.notify();
    }

    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        let dest = self.tab().path.clone();
        let cut = clip.cut;
        let paths = clip.paths;
        let n = paths.len();
        self.status = Some(if cut { "Moviendo…" } else { "Copiando…" }.into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { ops::copy_into(&paths, &dest, cut) })
                .await;
            this.update(cx, |app, cx| {
                match result {
                    Ok(_) => {
                        if cut {
                            app.clipboard = None;
                        }
                        app.status = Some(format!(
                            "{n} {} {}",
                            if n == 1 { "elemento" } else { "elementos" },
                            if cut { "movido" } else { "copiado" }
                        ));
                    }
                    Err(error) => app.status = Some(format!("Error: {error}")),
                }
                let active = app.active;
                app.load_tab(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn delete_selection(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let in_trash = self.tab().path == places::trash_dir();
        let n = paths.len();
        self.status = Some("Eliminando…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if in_trash {
                        for path in &paths {
                            ops::remove_path(path)?;
                        }
                        Ok(())
                    } else {
                        ops::trash(&paths)
                    }
                })
                .await;
            this.update(cx, |app, cx| {
                app.status = Some(match result {
                    Ok(()) => format!(
                        "{n} {} {}",
                        if n == 1 { "elemento" } else { "elementos" },
                        if in_trash {
                            "eliminado"
                        } else {
                            "movido a la papelera"
                        }
                    ),
                    Err(error) => format!("Error: {error}"),
                });
                let active = app.active;
                app.load_tab(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn share_selection(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<String> = self
            .selected_paths()
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        if paths.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")));
        self.status = Some("Ruta copiada al portapapeles".into());
        cx.notify();
    }

    pub(crate) fn select_all(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        let selected: HashSet<PathBuf> = tab
            .visible
            .iter()
            .map(|&i| tab.entries[i].path.clone())
            .collect();
        tab.selected = selected;
        tab.anchor = Some(0);
        cx.notify();
    }

    pub(crate) fn sort_by(&mut self, key: SortKey, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        if tab.sort_key == key {
            tab.sort_asc = !tab.sort_asc;
        } else {
            tab.sort_key = key;
            tab.sort_asc = true;
        }
        let (sort_key, sort_asc) = (tab.sort_key, tab.sort_asc);
        fs::sort_entries(&mut tab.entries, sort_key, sort_asc);
        let active = self.active;
        self.rebuild_visible(active);
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn set_sort(&mut self, key: SortKey, asc: bool, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        tab.sort_key = key;
        tab.sort_asc = asc;
        fs::sort_entries(&mut tab.entries, key, asc);
        let active = self.active;
        self.rebuild_visible(active);
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        let show_hidden = !self.tab().show_hidden;
        self.tab_mut().show_hidden = show_hidden;
        let active = self.active;
        self.rebuild_visible(active);
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn select_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        self.finish_rename(cx);
        self.active = ix;
        self.menu = None;
        self.search_active = false;
        self.path_edit = None;
        cx.notify();
    }

    pub(crate) fn new_tab(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.tabs.push(Tab::new(places::home_dir()));
        self.active = self.tabs.len() - 1;
        self.menu = None;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            window.remove_window();
            return;
        }
        if ix >= self.tabs.len() {
            return;
        }
        self.tabs.remove(ix);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if self.active > ix {
            self.active -= 1;
        }
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn next_tab(&mut self, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.active = (self.active + 1) % self.tabs.len();
            self.menu = None;
            cx.notify();
        }
    }

    pub(crate) fn prev_tab(&mut self, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
            self.menu = None;
            cx.notify();
        }
    }

    pub(crate) fn move_selection(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        let n = tab.visible.len();
        if n == 0 {
            return;
        }
        let current = tab.selected_visible_index();
        let next = match current {
            Some(i) => (i as isize + delta).clamp(0, n as isize - 1) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    n - 1
                }
            }
        };
        let path = tab.entries[tab.visible[next]].path.clone();
        if extend {
            let anchor = tab.anchor.unwrap_or(next);
            tab.anchor = Some(anchor);
            let (a, b) = if anchor <= next {
                (anchor, next)
            } else {
                (next, anchor)
            };
            let mut selected = HashSet::new();
            for i in a..=b {
                selected.insert(tab.entries[tab.visible[i]].path.clone());
            }
            tab.selected = selected;
        } else {
            tab.selected.clear();
            tab.selected.insert(path);
            tab.anchor = Some(next);
        }
        scroll_to_row(tab, next);
        cx.notify();
    }

    pub(crate) fn select_edge(&mut self, first: bool, extend: bool, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        let n = tab.visible.len();
        if n == 0 {
            return;
        }
        let next = if first { 0 } else { n - 1 };
        let path = tab.entries[tab.visible[next]].path.clone();
        if extend {
            let anchor = tab.anchor.unwrap_or(next);
            tab.anchor = Some(anchor);
            let (a, b) = if anchor <= next {
                (anchor, next)
            } else {
                (next, anchor)
            };
            let mut selected = HashSet::new();
            for i in a..=b {
                selected.insert(tab.entries[tab.visible[i]].path.clone());
            }
            tab.selected = selected;
        } else {
            tab.selected.clear();
            tab.selected.insert(path);
            tab.anchor = Some(next);
        }
        scroll_to_row(tab, next);
        cx.notify();
    }

    pub(crate) fn click_row(
        &mut self,
        visible_ix: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return;
        };
        let path = self.tab().entries[entry_ix].path.clone();
        if event.button == MouseButton::Right {
            if !self.tab().selected.contains(&path) {
                let tab = self.tab_mut();
                tab.selected.clear();
                tab.selected.insert(path.clone());
                tab.anchor = Some(visible_ix);
            }
            self.open_context_menu(event.position, Some(path), cx);
            return;
        }
        if event.click_count >= 2 {
            let tab = self.tab_mut();
            tab.selected.clear();
            tab.selected.insert(path.clone());
            tab.anchor = Some(visible_ix);
            self.open_path(&path, cx);
            return;
        }
        if self.rename.as_ref().is_some_and(|r| r.path != path) {
            self.finish_rename(cx);
        }
        let tab = self.tab_mut();
        if event.modifiers.shift {
            let anchor = tab.anchor.unwrap_or(visible_ix);
            let (a, b) = if anchor <= visible_ix {
                (anchor, visible_ix)
            } else {
                (visible_ix, anchor)
            };
            let mut selected = HashSet::new();
            for i in a..=b {
                if let Some(&ei) = tab.visible.get(i) {
                    selected.insert(tab.entries[ei].path.clone());
                }
            }
            tab.selected = selected;
        } else if event.modifiers.control {
            if !tab.selected.remove(&path) {
                tab.selected.insert(path.clone());
            }
            tab.anchor = Some(visible_ix);
        } else {
            tab.selected.clear();
            tab.selected.insert(path);
            tab.anchor = Some(visible_ix);
        }
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn click_empty(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.button == MouseButton::Right {
            self.open_context_menu(event.position, None, cx);
            return;
        }
        let tab = self.tab_mut();
        tab.selected.clear();
        tab.anchor = None;
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn open_context_menu(
        &mut self,
        pos: Point<Pixels>,
        target: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let has_clip = self.clipboard.is_some();
        let show_hidden = self.tab().show_hidden;
        let show_extensions = self.tab().show_extensions;
        let selected = self.selected_paths();
        let mut items = Vec::new();
        if let Some(path) = target {
            let is_dir = path.is_dir();
            let is_zip = !is_dir
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
            items.push(MenuItem {
                label: "Abrir".into(),
                icon: Some(if is_dir { "folder_open" } else { "document" }),
                shortcut: Some("Enter"),
                action: MenuAction::Open(path.clone()),
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Cortar".into(),
                icon: Some("cut"),
                shortcut: Some("Ctrl+X"),
                action: MenuAction::Cut,
                enabled: true,
                checked: false,
                separator_before: true,
            });
            items.push(MenuItem {
                label: "Copiar".into(),
                icon: Some("copy"),
                shortcut: Some("Ctrl+C"),
                action: MenuAction::Copy,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Cambiar nombre".into(),
                icon: Some("rename"),
                shortcut: Some("F2"),
                action: MenuAction::Rename,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Compartir".into(),
                icon: Some("share"),
                shortcut: None,
                action: MenuAction::Share,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Eliminar".into(),
                icon: Some("delete"),
                shortcut: Some("Supr"),
                action: MenuAction::Delete,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Comprimir en ZIP".into(),
                icon: Some("archive"),
                shortcut: None,
                action: MenuAction::Compress,
                enabled: !selected.is_empty(),
                checked: false,
                separator_before: true,
            });
            if is_zip {
                items.push(MenuItem {
                    label: "Extraer todo".into(),
                    icon: Some("folder_open"),
                    shortcut: None,
                    action: MenuAction::Extract(path.clone()),
                    enabled: true,
                    checked: false,
                    separator_before: false,
                });
            }
            items.push(MenuItem {
                label: "Copiar como ruta de acceso".into(),
                icon: Some("copy"),
                shortcut: None,
                action: MenuAction::CopyPath(path.clone()),
                enabled: true,
                checked: false,
                separator_before: true,
            });
            items.push(MenuItem {
                label: "Eliminar permanentemente".into(),
                icon: Some("delete"),
                shortcut: Some("Mayús+Supr"),
                action: MenuAction::DeletePermanent,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Propiedades".into(),
                icon: Some("info"),
                shortcut: Some("Alt+Enter"),
                action: MenuAction::Properties(path),
                enabled: true,
                checked: false,
                separator_before: true,
            });
        } else {
            let current = self.tab().path.clone();
            items.push(MenuItem {
                label: "Nueva carpeta".into(),
                icon: Some("folder_add"),
                shortcut: Some("Ctrl+Mayús+N"),
                action: MenuAction::NewFolder,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Documento de texto".into(),
                icon: Some("document"),
                shortcut: None,
                action: MenuAction::NewFile,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Pegar".into(),
                icon: Some("clipboard_paste"),
                shortcut: Some("Ctrl+V"),
                action: MenuAction::Paste,
                enabled: has_clip,
                checked: false,
                separator_before: true,
            });
            items.push(MenuItem {
                label: "Seleccionar todo".into(),
                icon: Some("checkmark"),
                shortcut: Some("Ctrl+A"),
                action: MenuAction::SelectAll,
                enabled: true,
                checked: false,
                separator_before: true,
            });
            items.push(MenuItem {
                label: "Actualizar".into(),
                icon: Some("arrow_clockwise"),
                shortcut: Some("F5"),
                action: MenuAction::Refresh,
                enabled: true,
                checked: false,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Mostrar archivos ocultos".into(),
                icon: Some("eye"),
                shortcut: None,
                action: MenuAction::ToggleHidden,
                enabled: true,
                checked: show_hidden,
                separator_before: true,
            });
            items.push(MenuItem {
                label: "Mostrar extensiones".into(),
                icon: Some("eye"),
                shortcut: None,
                action: MenuAction::ToggleExtensions,
                enabled: true,
                checked: show_extensions,
                separator_before: false,
            });
            items.push(MenuItem {
                label: "Propiedades".into(),
                icon: Some("info"),
                shortcut: None,
                action: MenuAction::Properties(current),
                enabled: true,
                checked: false,
                separator_before: true,
            });
        }
        self.menu = Some(Menu {
            pos,
            anchor: None,
            items,
            highlight: None,
        });
        cx.notify();
    }

    pub(crate) fn open_new_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let items = vec![
            MenuItem {
                label: "Carpeta".into(),
                icon: Some("folder_add"),
                shortcut: Some("Ctrl+Mayús+N"),
                action: MenuAction::NewFolder,
                enabled: true,
                checked: false,
                separator_before: false,
            },
            MenuItem {
                label: "Documento de texto".into(),
                icon: Some("document"),
                shortcut: None,
                action: MenuAction::NewFile,
                enabled: true,
                checked: false,
                separator_before: false,
            },
        ];
        self.menu = Some(Menu {
            pos: point(anchor.left, anchor.bottom),
            anchor: Some(anchor),
            items,
            highlight: None,
        });
        cx.notify();
    }

    pub(crate) fn open_sort_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let tab = self.tab();
        let (key, asc) = (tab.sort_key, tab.sort_asc);
        let item = |label: &str,
                    icon: Option<&'static str>,
                    action: MenuAction,
                    checked: bool,
                    separator_before: bool| MenuItem {
            label: label.into(),
            icon,
            shortcut: None,
            action,
            enabled: true,
            checked,
            separator_before,
        };
        let items = vec![
            item(
                "Nombre",
                Some("arrow_sort"),
                MenuAction::SetSort(SortKey::Name, true),
                key == SortKey::Name,
                false,
            ),
            item(
                "Fecha de modificación",
                Some("arrow_sort"),
                MenuAction::SetSort(SortKey::Modified, true),
                key == SortKey::Modified,
                false,
            ),
            item(
                "Tipo",
                Some("arrow_sort"),
                MenuAction::SetSort(SortKey::Type, true),
                key == SortKey::Type,
                false,
            ),
            item(
                "Tamaño",
                Some("arrow_sort"),
                MenuAction::SetSort(SortKey::Size, true),
                key == SortKey::Size,
                false,
            ),
            item(
                "Ascendente",
                Some("chevron_up"),
                MenuAction::SetSort(key, true),
                asc,
                true,
            ),
            item(
                "Descendente",
                Some("chevron_down"),
                MenuAction::SetSort(key, false),
                !asc,
                false,
            ),
        ];
        self.menu = Some(Menu {
            pos: point(anchor.left, anchor.bottom),
            anchor: Some(anchor),
            items,
            highlight: None,
        });
        cx.notify();
    }

    pub(crate) fn open_view_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let show_hidden = self.tab().show_hidden;
        let show_extensions = self.tab().show_extensions;
        let items = vec![
            MenuItem {
                label: "Detalles".into(),
                icon: Some("text_description"),
                shortcut: None,
                action: MenuAction::Noop,
                enabled: true,
                checked: true,
                separator_before: false,
            },
            MenuItem {
                label: "Mostrar archivos ocultos".into(),
                icon: Some("eye"),
                shortcut: None,
                action: MenuAction::ToggleHidden,
                enabled: true,
                checked: show_hidden,
                separator_before: true,
            },
            MenuItem {
                label: "Mostrar extensiones".into(),
                icon: Some("eye"),
                shortcut: None,
                action: MenuAction::ToggleExtensions,
                enabled: true,
                checked: show_extensions,
                separator_before: false,
            },
        ];
        self.menu = Some(Menu {
            pos: point(anchor.left, anchor.bottom),
            anchor: Some(anchor),
            items,
            highlight: None,
        });
        cx.notify();
    }

    pub(crate) fn open_more_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let selected = self.selected_paths();
        let in_trash = self.tab().path == places::trash_dir();
        let mut items = vec![
            MenuItem {
                label: "Seleccionar todo".into(),
                icon: Some("checkmark"),
                shortcut: Some("Ctrl+A"),
                action: MenuAction::SelectAll,
                enabled: true,
                checked: false,
                separator_before: false,
            },
            MenuItem {
                label: "Nada".into(),
                icon: Some("dismiss"),
                shortcut: None,
                action: MenuAction::SelectNone,
                enabled: !selected.is_empty(),
                checked: false,
                separator_before: false,
            },
            MenuItem {
                label: "Invertir selección".into(),
                icon: Some("checkmark_circle"),
                shortcut: None,
                action: MenuAction::InvertSelection,
                enabled: true,
                checked: false,
                separator_before: false,
            },
            MenuItem {
                label: "Actualizar".into(),
                icon: Some("arrow_clockwise"),
                shortcut: Some("F5"),
                action: MenuAction::Refresh,
                enabled: true,
                checked: false,
                separator_before: true,
            },
            MenuItem {
                label: "Nueva pestaña".into(),
                icon: Some("add"),
                shortcut: Some("Ctrl+T"),
                action: MenuAction::NewTab,
                enabled: true,
                checked: false,
                separator_before: true,
            },
            MenuItem {
                label: "Cerrar pestaña".into(),
                icon: Some("dismiss"),
                shortcut: Some("Ctrl+W"),
                action: MenuAction::CloseTab,
                enabled: true,
                checked: false,
                separator_before: false,
            },
        ];
        if selected.len() == 1 {
            items.push(MenuItem {
                label: "Propiedades".into(),
                icon: Some("info"),
                shortcut: Some("Alt+Enter"),
                action: MenuAction::Properties(selected[0].clone()),
                enabled: true,
                checked: false,
                separator_before: true,
            });
        }
        if in_trash {
            items.push(MenuItem {
                label: "Vaciar Papelera de reciclaje".into(),
                icon: Some("delete"),
                shortcut: None,
                action: MenuAction::EmptyTrash,
                enabled: true,
                checked: false,
                separator_before: true,
            });
        }
        self.menu = Some(Menu {
            pos: point(anchor.left, anchor.bottom),
            anchor: Some(anchor),
            items,
            highlight: None,
        });
        cx.notify();
    }

    pub(crate) fn perform_action(
        &mut self,
        action: MenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            MenuAction::Open(path) => self.open_path(&path, cx),
            MenuAction::Cut => self.copy_selection(true, cx),
            MenuAction::Copy => self.copy_selection(false, cx),
            MenuAction::Paste => self.paste(cx),
            MenuAction::Rename => self.begin_rename(cx),
            MenuAction::Share => self.share_selection(cx),
            MenuAction::Delete => self.delete_selection(cx),
            MenuAction::DeletePermanent => self.delete_selection_permanent(cx),
            MenuAction::NewFolder => self.new_folder(cx),
            MenuAction::NewFile => self.new_file(cx),
            MenuAction::Compress => self.compress_selection(cx),
            MenuAction::Extract(path) => self.extract_selection(path, cx),
            MenuAction::Properties(path) => self.open_properties(path, cx),
            MenuAction::SelectAll => self.select_all(cx),
            MenuAction::SelectNone => self.select_none(cx),
            MenuAction::InvertSelection => self.invert_selection(cx),
            MenuAction::Refresh => self.reload_active(cx),
            MenuAction::ToggleHidden => self.toggle_hidden(cx),
            MenuAction::ToggleExtensions => self.toggle_extensions(cx),
            MenuAction::EmptyTrash => self.empty_trash(cx),
            MenuAction::SetSort(key, asc) => self.set_sort(key, asc, cx),
            MenuAction::CopyPath(path) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                self.status = Some("Ruta copiada".into());
                cx.notify();
            }
            MenuAction::NewTab => self.new_tab(cx),
            MenuAction::CloseTab => {
                let active = self.active;
                self.close_tab(active, window, cx);
            }
            MenuAction::Noop => {}
        }
    }

    pub(crate) fn text_char(ks: &Keystroke) -> Option<&str> {
        if ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform {
            return None;
        }
        let ch = ks.key_char.as_deref()?;
        if ch.is_empty() || ch.chars().any(|c| c.is_control()) {
            return None;
        }
        Some(ch)
    }

    pub(crate) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = ks.modifiers;

        if self.menu.is_some() {
            match key {
                "escape" => {
                    self.menu = None;
                }
                "down" | "up" => {
                    if let Some(menu) = self.menu.as_mut() {
                        let len = menu.items.len();
                        let quick = menu.items.iter().any(|it| is_quick_action(&it.action));
                        let step: isize = if key == "down" { 1 } else { -1 };
                        let mut ix = match menu.highlight {
                            Some(cur) => cur as isize,
                            None if step > 0 => -1,
                            None => len as isize,
                        };
                        if len > 0 {
                            for _ in 0..len {
                                ix = (ix + step).rem_euclid(len as isize);
                                let item = &menu.items[ix as usize];
                                if item.enabled && !(quick && is_quick_action(&item.action)) {
                                    menu.highlight = Some(ix as usize);
                                    break;
                                }
                            }
                        }
                    }
                }
                "enter" => {
                    if let Some(menu) = self.menu.take()
                        && let Some(ix) = menu.highlight
                        && let Some(item) = menu.items.get(ix)
                        && item.enabled
                    {
                        let action = item.action.clone();
                        self.perform_action(action, _window, cx);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        if self.properties.is_some() {
            if matches!(key, "escape" | "enter") {
                self.properties = None;
                cx.notify();
            }
            return;
        }

        if self.rename.is_some() {
            let mut commit = false;
            let mut cancel = false;
            if let Some(rename) = self.rename.as_mut() {
                match key {
                    "enter" => commit = true,
                    "escape" => cancel = true,
                    "backspace" => {
                        rename.text.pop();
                    }
                    "space" => rename.text.push(' '),
                    _ => {
                        if let Some(ch) = Self::text_char(ks) {
                            rename.text.push_str(ch);
                        }
                    }
                }
            }
            if commit {
                self.finish_rename(cx);
            }
            if cancel {
                self.rename = None;
            }
            cx.notify();
            return;
        }

        if self.path_edit.is_some() {
            let mut commit = false;
            let mut cancel = false;
            if let Some(edit) = self.path_edit.as_mut() {
                match key {
                    "enter" => commit = true,
                    "escape" => cancel = true,
                    "backspace" => {
                        edit.text.pop();
                    }
                    "space" => edit.text.push(' '),
                    _ => {
                        if let Some(ch) = Self::text_char(ks) {
                            edit.text.push_str(ch);
                        }
                    }
                }
            }
            if commit {
                let text = self.path_edit.take().map(|e| e.text).unwrap_or_default();
                self.navigate_to(PathBuf::from(text), cx);
            }
            if cancel {
                self.path_edit = None;
            }
            cx.notify();
            return;
        }

        if self.search_active {
            match key {
                "escape" => {
                    self.search_active = false;
                    self.tab_mut().filter.clear();
                    let active = self.active;
                    self.rebuild_visible(active);
                }
                "enter" => {
                    self.search_active = false;
                }
                "backspace" => {
                    self.tab_mut().filter.pop();
                    let active = self.active;
                    self.rebuild_visible(active);
                }
                "space" => {
                    self.tab_mut().filter.push(' ');
                    let active = self.active;
                    self.rebuild_visible(active);
                }
                "up" => self.move_selection(-1, mods.shift, cx),
                "down" => self.move_selection(1, mods.shift, cx),
                _ => {
                    if let Some(ch) = Self::text_char(ks) {
                        self.tab_mut().filter.push_str(ch);
                        let active = self.active;
                        self.rebuild_visible(active);
                    }
                }
            }
            cx.notify();
            return;
        }

        if mods.control {
            match key {
                "c" => self.copy_selection(false, cx),
                "x" => self.copy_selection(true, cx),
                "v" => self.paste(cx),
                "a" => self.select_all(cx),
                "l" => {
                    self.path_edit = Some(PathEdit {
                        text: self.tab().path.display().to_string(),
                    });
                    self.search_active = false;
                    self.menu = None;
                }
                "f" => {
                    self.search_active = true;
                    self.path_edit = None;
                    self.menu = None;
                }
                "t" => self.new_tab(cx),
                "w" => {
                    let active = self.active;
                    self.close_tab(active, _window, cx);
                }
                "r" => self.reload_active(cx),
                "n" if mods.shift => self.new_folder(cx),
                "tab" => {
                    if mods.shift {
                        self.prev_tab(cx);
                    } else {
                        self.next_tab(cx);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        if mods.alt {
            match key {
                "left" => self.go_back(cx),
                "right" => self.go_forward(cx),
                "up" => self.go_up(cx),
                "enter" => {
                    let paths = self.selected_paths();
                    if paths.len() == 1 {
                        self.open_properties(paths[0].clone(), cx);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        match key {
            "up" => self.move_selection(-1, mods.shift, cx),
            "down" => self.move_selection(1, mods.shift, cx),
            "pageup" => self.move_selection(-10, mods.shift, cx),
            "pagedown" => self.move_selection(10, mods.shift, cx),
            "home" => self.select_edge(true, mods.shift, cx),
            "end" => self.select_edge(false, mods.shift, cx),
            "enter" => self.open_selected(cx),
            "backspace" => self.go_back(cx),
            "f2" => self.begin_rename(cx),
            "delete" => {
                if mods.shift {
                    self.delete_selection_permanent(cx);
                } else {
                    self.delete_selection(cx);
                }
            }
            "f5" => self.reload_active(cx),
            "escape" => {
                self.menu = None;
                let tab = self.tab_mut();
                tab.selected.clear();
                tab.anchor = None;
            }
            _ => {
                if !mods.shift
                    && !mods.platform
                    && !mods.function
                    && let Some(ch) = Self::text_char(ks)
                    && ch.chars().count() == 1
                {
                    self.search_active = true;
                    let tab = self.tab_mut();
                    tab.filter.clear();
                    tab.filter.push_str(ch);
                    let active = self.active;
                    self.rebuild_visible(active);
                }
            }
        }
        cx.notify();
    }
}

impl Focusable for FileManagerApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
