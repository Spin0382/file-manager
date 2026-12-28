use crate::app::{
    ConfirmDialog, ConflictDialog, FileManagerApp, Menu, MenuAnchor, OpenWithState,
    PropertiesState, PropertiesTab, RenameState, Tab, ViewMode,
};
use crate::fs::{self, Entry, SortKey};
use crate::ops::ConflictPolicy;
use crate::places;
use crate::theme::Palette;
use gpui::prelude::*;
use gpui::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type BoundsCell = Rc<Cell<Bounds<Pixels>>>;

fn bounds_probe(cell: BoundsCell) -> Canvas<()> {
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn anchor_from(cell: &BoundsCell, align_right: bool) -> MenuAnchor {
    MenuAnchor::from_bounds(cell.get(), align_right)
}

fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .text_color(rgb(color))
}

fn folder_icon(p: Palette) -> Div {
    div()
        .relative()
        .size(px(16.))
        .flex_none()
        .child(
            div()
                .absolute()
                .left(px(1.))
                .top(px(2.))
                .w(px(7.))
                .h(px(4.))
                .rounded_t(px(2.))
                .bg(rgb(p.folder_back)),
        )
        .child(
            div()
                .absolute()
                .left(px(1.))
                .top(px(4.))
                .w(px(14.))
                .h(px(10.))
                .rounded(px(2.))
                .bg(rgb(p.folder_front)),
        )
}

fn cursor_div(p: Palette) -> Div {
    div().w(px(1.)).h(px(16.)).flex_none().bg(rgb(p.accent))
}

fn file_icon_element(entry: &Entry, p: Palette) -> AnyElement {
    if entry.is_dir() {
        folder_icon(p).into_any_element()
    } else {
        icon(fs::file_icon(entry), 16., fs::file_icon_color(entry, p)).into_any_element()
    }
}

fn divider(p: Palette) -> Div {
    div()
        .w(px(1.))
        .h(px(20.))
        .mx_1()
        .flex_none()
        .bg(rgb(p.border))
}

#[allow(clippy::too_many_arguments)]
fn cmd_button(
    p: Palette,
    id: &'static str,
    label: &'static str,
    icon_name: &'static str,
    chevron: bool,
    enabled: bool,
    bounds: Option<BoundsCell>,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap_1()
        .h(px(30.))
        .px_2()
        .rounded(px(4.))
        .flex_none()
        .text_color(rgb(if enabled { p.text } else { p.text_disabled }))
        .child(icon(
            icon_name,
            16.,
            if enabled { p.icon } else { p.text_disabled },
        ));
    if !label.is_empty() {
        el = el.child(label);
    }
    if chevron {
        el = el.child(icon("chevron_down", 10., p.icon_muted));
    }
    if let Some(cell) = bounds {
        el = el.child(bounds_probe(cell));
    }
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_hover)))
            .on_mouse_down(MouseButton::Left, on_down);
    }
    el
}

fn nav_button(
    p: Palette,
    id: &'static str,
    icon_name: &'static str,
    enabled: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(30.))
        .flex_none()
        .rounded(px(4.))
        .child(icon(
            icon_name,
            16.,
            if enabled { p.icon } else { p.text_disabled },
        ));
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_hover)))
            .on_mouse_down(MouseButton::Left, on_down);
    }
    el
}

fn display_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => stem.to_string(),
        _ => name.to_string(),
    }
}

fn text_with_cursor(
    text: &str,
    cursor: usize,
    selection: Option<(usize, usize)>,
    p: Palette,
) -> Vec<AnyElement> {
    let len = text.len();
    let cursor = cursor.min(len);
    let sel = selection.and_then(|(start, end)| {
        let start = start.min(len);
        let end = end.min(len);
        if start < end {
            Some((start, end))
        } else {
            None
        }
    });
    let mut bounds = vec![0usize, len, cursor];
    if let Some((start, end)) = sel {
        bounds.push(start);
        bounds.push(end);
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut out: Vec<AnyElement> = Vec::new();
    for pair in bounds.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a == cursor {
            out.push(cursor_div(p).into_any_element());
        }
        if a == b {
            continue;
        }
        let chunk = text[a..b].to_string();
        let selected = sel.is_some_and(|(start, end)| a >= start && b <= end);
        let mut span = div().flex_none().child(chunk);
        if selected {
            span = span
                .bg(rgb(p.accent))
                .text_color(rgb(p.accent_text))
                .rounded(px(2.));
        }
        out.push(span.into_any_element());
    }
    if cursor == len {
        out.push(cursor_div(p).into_any_element());
    }
    out
}

fn rename_box(rename: &RenameState, p: Palette) -> Div {
    div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .h(px(24.))
        .px_1()
        .bg(rgb(p.bg_input))
        .border_1()
        .border_color(rgb(p.accent))
        .rounded(px(2.))
        .overflow_hidden()
        .children(text_with_cursor(
            &rename.text,
            rename.cursor,
            rename.selection,
            p,
        ))
}

fn file_icon_sized(entry: &Entry, p: Palette, size: f32) -> AnyElement {
    if entry.is_dir() {
        icon("folder", size, p.folder_front).into_any_element()
    } else {
        icon(fs::file_icon(entry), size, fs::file_icon_color(entry, p)).into_any_element()
    }
}

fn tab_title(path: &Path) -> String {
    if path == places::home_dir() {
        return "Inicio".into();
    }
    if path == Path::new("/") {
        return "Este equipo".into();
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string())
}

fn detail_row(label: &'static str, value: String, p: Palette) -> Div {
    div()
        .flex()
        .gap_2()
        .text_xs()
        .child(
            div()
                .w(px(84.))
                .flex_none()
                .text_color(rgb(p.text_secondary))
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

impl FileManagerApp {
    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let maximized = window.is_maximized();
        div()
            .flex()
            .items_center()
            .h(px(40.))
            .flex_none()
            .bg(rgb(p.bg))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, event: &MouseDownEvent, window, _| {
                            if event.click_count >= 2 {
                                window.titlebar_double_click();
                            } else {
                                window.start_window_move();
                            }
                        }),
                    )
                    .children(
                        self.tabs
                            .iter()
                            .enumerate()
                            .map(|(ix, tab)| self.render_tab(ix, tab, cx)),
                    )
                    .child(
                        div()
                            .id("new-tab")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .ml_1()
                            .flex_none()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.bg_hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.new_tab(cx);
                                }),
                            )
                            .child(icon("add", 16., p.icon)),
                    ),
            )
            .child(self.render_window_controls(maximized, cx))
    }

    fn render_tab(&self, ix: usize, tab: &Tab, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let active = ix == self.active;
        let title = tab_title(&tab.path);
        let is_home = tab.path == places::home_dir();
        let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_cell = cell.clone();
        let menu_cell = cell.clone();
        div()
            .id(("tab", ix))
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.))
            .w(px(200.))
            .mx_1()
            .flex_none()
            .px_2()
            .rounded(px(8.))
            .when(active, |el| el.bg(rgb(p.bg_tab_active)))
            .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
            .cursor_pointer()
            .child(bounds_probe(probe_cell))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select_tab(ix, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select_tab(ix, cx);
                    this.open_tab_menu(anchor_from(&menu_cell, false), cx);
                }),
            )
            .child(if is_home {
                icon("home", 16., p.icon).into_any_element()
            } else {
                folder_icon(p).into_any_element()
            })
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(
                div()
                    .id(("tab-close", ix))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .flex_none()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(ix, window, cx);
                        }),
                    )
                    .child(icon("dismiss", 12., p.icon_muted)),
            )
    }

    fn render_window_controls(&self, maximized: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .h_full()
            .flex_none()
            .child(
                div()
                    .id("win-min")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(46.))
                    .h_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, window, cx| {
                            cx.stop_propagation();
                            window.minimize_window();
                        }),
                    )
                    .child(icon("subtract", 14., p.icon)),
            )
            .child(
                div()
                    .id("win-max")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(46.))
                    .h_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, window, cx| {
                            cx.stop_propagation();
                            window.zoom_window();
                        }),
                    )
                    .child(icon(
                        if maximized {
                            "square_multiple"
                        } else {
                            "maximize"
                        },
                        14.,
                        p.icon,
                    )),
            )
            .child(
                div()
                    .id("win-close")
                    .group("win-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(46.))
                    .h_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.close_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, window, cx| {
                            cx.stop_propagation();
                            window.remove_window();
                        }),
                    )
                    .child(
                        icon("dismiss", 14., p.icon)
                            .group_hover("win-close", |s| s.text_color(rgb(0xFFFFFF))),
                    ),
            )
    }

    fn render_addressbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let can_back = tab.history_pos > 0;
        let can_fwd = tab.history_pos + 1 < tab.history.len();
        let can_up = tab.path.parent().is_some();
        div()
            .flex()
            .items_center()
            .gap_1()
            .h(px(40.))
            .flex_none()
            .px_2()
            .bg(rgb(p.bg))
            .child(nav_button(
                p,
                "nav-back",
                "arrow_left",
                can_back,
                cx.listener(|this, _, _, cx| this.go_back(cx)),
            ))
            .child(nav_button(
                p,
                "nav-fwd",
                "arrow_right",
                can_fwd,
                cx.listener(|this, _, _, cx| this.go_forward(cx)),
            ))
            .child(nav_button(
                p,
                "nav-up",
                "arrow_up",
                can_up,
                cx.listener(|this, _, _, cx| this.go_up(cx)),
            ))
            .child(nav_button(
                p,
                "nav-refresh",
                "arrow_clockwise",
                true,
                cx.listener(|this, _, _, cx| this.reload_active(cx)),
            ))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .px_2()
                    .rounded(px(4.))
                    .bg(rgb(p.bg_input))
                    .border_1()
                    .border_color(rgb(if self.path_edit.is_some() {
                        p.accent
                    } else {
                        p.border
                    }))
                    .child({
                        let addr_cell = self.address_bounds.clone();
                        canvas(move |bounds, _, _| addr_cell.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                    })
                    .when_some(self.path_edit.as_ref(), |el, edit| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .children(text_with_cursor(
                                    &edit.text,
                                    self.path_edit_cursor(),
                                    self.path_edit_selection(),
                                    p,
                                )),
                        )
                    })
                    .when(self.path_edit.is_none(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .children(self.breadcrumbs(cx)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .cursor_text()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.begin_path_edit(cx);
                                    }),
                                ),
                        )
                    }),
            )
            .child(self.render_searchbox(cx))
    }

    fn breadcrumbs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let path = &self.tab().path;
        let home = places::home_dir();
        let mut crumbs: Vec<(String, PathBuf)> = Vec::new();
        if path == &home {
            crumbs.push(("Inicio".into(), home.clone()));
        } else if let Ok(rest) = path.strip_prefix(&home) {
            crumbs.push(("Inicio".into(), home.clone()));
            let mut acc = home.clone();
            for comp in rest.components() {
                acc.push(comp.as_os_str());
                crumbs.push((comp.as_os_str().to_string_lossy().into_owned(), acc.clone()));
            }
        } else {
            crumbs.push(("Este equipo".into(), PathBuf::from("/")));
            let mut acc = PathBuf::from("/");
            for comp in path.components().skip(1) {
                acc.push(comp.as_os_str());
                crumbs.push((comp.as_os_str().to_string_lossy().into_owned(), acc.clone()));
            }
        }
        let mut out: Vec<AnyElement> = Vec::new();
        for (i, (label, crumb_path)) in crumbs.into_iter().enumerate() {
            if i > 0 {
                out.push(icon("chevron_right", 12., p.icon_muted).into_any_element());
            }
            let target = crumb_path.clone();
            out.push(
                div()
                    .id(SharedString::from(format!(
                        "crumb-{i}-{}",
                        target.display()
                    )))
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .px_2()
                    .flex_none()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.navigate_to(target.clone(), cx);
                        }),
                    )
                    .child(label)
                    .into_any_element(),
            );
        }
        out
    }

    fn render_searchbox(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let tab = self.tab();
        let folder = if tab.path == places::home_dir() {
            "Inicio".to_string()
        } else if tab.path == Path::new("/") {
            "Este equipo".to_string()
        } else {
            tab.path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| tab.path.display().to_string())
        };
        let placeholder = format!("Buscar en {folder}");
        let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_cell = cell.clone();
        let menu_cell = cell.clone();
        let has_filter = !tab.filter.is_empty();
        div()
            .id("search-box")
            .relative()
            .flex()
            .items_center()
            .gap_1()
            .w(px(240.))
            .flex_none()
            .h(px(32.))
            .px_2()
            .rounded(px(4.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(if self.search_active {
                p.accent
            } else {
                p.border
            }))
            .cursor_text()
            .child(bounds_probe(probe_cell))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search_active = true;
                    this.path_edit = None;
                    this.menu = None;
                    cx.notify();
                }),
            )
            .child(icon("search", 14., p.icon_muted))
            .when(tab.filter.is_empty(), |el| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(p.text_secondary))
                        .child(placeholder),
                )
            })
            .when(!tab.filter.is_empty(), |el| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(tab.filter.clone()),
                )
            })
            .when(self.search_active, |el| el.child(cursor_div(p)))
            .when(has_filter, |el| {
                el.child(
                    div()
                        .id("search-options")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_search_options_menu(anchor_from(&menu_cell, true), cx);
                            }),
                        )
                        .child(icon("chevron_down", 10., p.icon_muted)),
                )
                .child(
                    div()
                        .id("search-clear")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.clear_search(cx);
                            }),
                        )
                        .child(icon("dismiss", 10., p.icon_muted)),
                )
            })
    }

    fn render_commandbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let has_sel = !tab.selected.is_empty();
        let has_clip = self.clipboard.is_some();
        let new_cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let sort_cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let view_cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let more_cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let new_menu = new_cell.clone();
        let sort_menu = sort_cell.clone();
        let view_menu = view_cell.clone();
        let more_menu = more_cell.clone();
        div()
            .flex()
            .items_center()
            .gap_1()
            .h(px(40.))
            .flex_none()
            .px_2()
            .bg(rgb(p.bg))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(cmd_button(
                p,
                "cmd-new",
                "Nuevo",
                "folder_add",
                true,
                true,
                Some(new_cell),
                cx.listener(move |this, _, _, cx| {
                    this.open_new_menu(anchor_from(&new_menu, false), cx)
                }),
            ))
            .child(divider(p))
            .child(cmd_button(
                p,
                "cmd-cut",
                "Cortar",
                "cut",
                false,
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.copy_selection(true, cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-copy",
                "Copiar",
                "copy",
                false,
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.copy_selection(false, cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-paste",
                "Pegar",
                "clipboard_paste",
                false,
                has_clip,
                None,
                cx.listener(|this, _, _, cx| this.paste(cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-rename",
                "Cambiar nombre",
                "rename",
                false,
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.begin_rename(cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-share",
                "Compartir",
                "share",
                false,
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.share_selection(cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-delete",
                "Eliminar",
                "delete",
                false,
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.delete_selection(cx)),
            ))
            .child(divider(p))
            .child(cmd_button(
                p,
                "cmd-sort",
                "Ordenar",
                "arrow_sort",
                true,
                true,
                Some(sort_cell),
                cx.listener(move |this, _, _, cx| {
                    this.open_sort_menu(anchor_from(&sort_menu, false), cx)
                }),
            ))
            .child(cmd_button(
                p,
                "cmd-view",
                "Ver",
                "eye",
                true,
                true,
                Some(view_cell),
                cx.listener(move |this, _, _, cx| {
                    this.open_view_menu(anchor_from(&view_menu, false), cx)
                }),
            ))
            .child(cmd_button(
                p,
                "cmd-more",
                "Más opciones",
                "more_horizontal",
                false,
                true,
                Some(more_cell),
                cx.listener(move |this, _, _, cx| {
                    this.open_more_menu(anchor_from(&more_menu, false), cx)
                }),
            ))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let current = self.tab().path.clone();
        div()
            .flex()
            .flex_col()
            .w(px(220.))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_sidebar))
            .border_r_1()
            .border_color(rgb(p.border))
            .py_1()
            .children(self.places.iter().enumerate().map(|(ix, place)| {
                let active = current == place.path;
                let path = place.path.clone();
                let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
                let probe_cell = cell.clone();
                let menu_cell = cell.clone();
                div()
                    .id(("place", ix))
                    .relative()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(32.))
                    .mx_1()
                    .px_2()
                    .flex_none()
                    .rounded(px(4.))
                    .when(active, |el| el.bg(rgb(p.bg_hover)))
                    .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
                    .cursor_pointer()
                    .child(bounds_probe(probe_cell))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.navigate_to(path.clone(), cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_place_menu(anchor_from(&menu_cell, false), ix, cx);
                        }),
                    )
                    .when(active, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(6.))
                                .w(px(3.))
                                .h(px(20.))
                                .rounded(px(2.))
                                .bg(rgb(p.accent)),
                        )
                    })
                    .child(icon(place.icon, 16., p.icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(place.label.clone()),
                    )
            }))
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let viewport_h = (f32::from(window.viewport_size().height) - 176.0).max(32.0);
        let (
            view_mode,
            len,
            loading,
            error,
            empty,
            empty_text,
            offset,
            scroll,
            columns,
            cell_h,
            cell_w,
            list_top,
        ) = {
            let tab = self.tab();
            let view_mode = tab.view_mode;
            let len = tab.visible.len();
            let loading = tab.loading || tab.search_loading;
            let error = tab.error.clone();
            let empty = len == 0 && !loading && error.is_none();
            let empty_text = if tab.filter.is_empty() {
                "Esta carpeta está vacía."
            } else {
                "No hay resultados."
            };
            let offset = -f32::from(tab.scroll.offset().y);
            let scroll = tab.scroll.clone();
            let list_width = f32::from(tab.scroll.bounds().size.width);
            let width = if list_width > 0.0 {
                list_width
            } else {
                (f32::from(window.viewport_size().width) - 228.0).max(120.0)
            };
            let columns = view_mode.columns(width).max(1);
            let (_, cell_h) = view_mode.cell_size();
            let cell_w = if view_mode.is_icons() {
                width / columns as f32
            } else {
                width
            };
            let list_top = f32::from(tab.scroll.bounds().origin.y);
            (
                view_mode, len, loading, error, empty, empty_text, offset, scroll, columns, cell_h,
                cell_w, list_top,
            )
        };
        let row_h = if view_mode.is_icons() {
            cell_h
        } else {
            view_mode.row_height()
        };
        let total_rows = if view_mode.is_icons() {
            len.div_ceil(columns)
        } else {
            len
        };
        let content_h = total_rows as f32 * row_h;
        let max_offset = (content_h - viewport_h).max(0.0);
        let offset = offset.clamp(0.0, max_offset);
        let first_row = if total_rows == 0 {
            0
        } else {
            ((offset / row_h).floor() as usize).min(total_rows - 1)
        };
        let visible_rows = (viewport_h / row_h).ceil() as usize + 2;
        let end_row = (first_row + visible_rows).min(total_rows);
        let top = first_row as f32 * row_h;
        let bottom = (total_rows - end_row) as f32 * row_h;
        let rows: Vec<AnyElement> = if view_mode.is_icons() {
            (first_row..end_row)
                .map(|row| {
                    let start = row * columns;
                    let end = (start + columns).min(len);
                    let mut cells: Vec<AnyElement> = Vec::new();
                    for ix in start..end {
                        cells.push(
                            self.render_icon_cell(ix, cell_w, cell_h, cx)
                                .into_any_element(),
                        );
                    }
                    div()
                        .flex()
                        .flex_none()
                        .h(px(cell_h))
                        .w_full()
                        .children(cells)
                        .into_any_element()
                })
                .collect()
        } else if view_mode == ViewMode::List {
            (first_row..end_row)
                .map(|ix| self.render_list_row(ix, cx).into_any_element())
                .collect()
        } else {
            (first_row..end_row)
                .map(|ix| self.render_row(ix, cx).into_any_element())
                .collect()
        };
        let show_scrollbar = content_h > viewport_h + 1.0;
        let thumb_h = if content_h > 0.0 {
            (viewport_h * viewport_h / content_h)
                .max(24.0)
                .min(viewport_h)
        } else {
            0.0
        };
        let thumb_top = if max_offset > 0.0 {
            (offset / max_offset) * (viewport_h - thumb_h)
        } else {
            0.0
        };
        let header = if view_mode == ViewMode::Details {
            Some(self.render_list_header(cx))
        } else {
            None
        };
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(p.bg_content))
            .when_some(header, |el, header| el.child(header))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("file-list")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    this.click_empty(event, cx)
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    this.click_empty(event, cx)
                                }),
                            )
                            .when(top > 0.0, |el| {
                                el.child(div().h(px(top)).w_full().flex_none())
                            })
                            .children(rows)
                            .when(bottom > 0.0, |el| {
                                el.child(div().h(px(bottom)).w_full().flex_none())
                            }),
                    )
                    .when(loading, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.text_secondary))
                                .child("Cargando…"),
                        )
                    })
                    .when_some(error, |el, error| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.danger))
                                .child(error),
                        )
                    })
                    .when(empty, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.text_secondary))
                                .child(empty_text),
                        )
                    })
                    .when(show_scrollbar, |el| {
                        el.child(
                            div()
                                .id("list-scrollbar")
                                .absolute()
                                .right(px(2.))
                                .top(px(2.))
                                .w(px(8.))
                                .h(px(viewport_h - 4.0))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        let rel = (f32::from(event.position.y) - list_top)
                                            .clamp(0.0, viewport_h);
                                        let ratio = rel / viewport_h;
                                        let target = (ratio * content_h - viewport_h / 2.0)
                                            .clamp(0.0, max_offset);
                                        this.tab().scroll.set_offset(point(px(0.), px(-target)));
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(1.))
                                        .top(px(thumb_top))
                                        .w(px(6.))
                                        .h(px(thumb_h))
                                        .rounded(px(3.))
                                        .bg(rgb(p.scrollbar)),
                                ),
                        )
                    }),
            );
        let mut row = div().flex().flex_1().min_w_0().min_h_0().child(main);
        if self.details_pane {
            row = row.child(self.render_details_pane(cx));
        }
        if self.preview_pane {
            row = row.child(self.render_preview_pane(cx));
        }
        row
    }

    fn render_details_pane(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let entry = tab
            .visible
            .iter()
            .filter_map(|&ix| {
                let entry = &tab.entries[ix];
                if tab.selected.contains(&entry.path) {
                    Some(entry)
                } else {
                    None
                }
            })
            .next();
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .px_3()
                .flex_none()
                .border_b_1()
                .border_color(rgb(p.border))
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child("Detalles")
                .into_any_element(),
        );
        if let Some(entry) = entry {
            let name = entry.name.clone();
            let kind = fs::type_label(entry).to_string();
            let modified = entry
                .modified
                .map(fs::format_date)
                .unwrap_or_else(|| "—".into());
            let size = if entry.is_dir() {
                "—".to_string()
            } else {
                fs::format_size(entry.size)
            };
            let location = entry
                .path
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default();
            let path = entry.path.clone();
            children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .py_2()
                            .child(file_icon_sized(entry, p, 48.)),
                    )
                    .child(div().text_sm().child(name))
                    .child(detail_row("Tipo", kind, p))
                    .child(detail_row("Ubicación", location, p))
                    .child(detail_row("Tamaño", size, p))
                    .child(detail_row("Modificado", modified, p))
                    .into_any_element(),
            );
            children.push(
                div()
                    .px_3()
                    .pb_3()
                    .child(
                        div()
                            .id("details-props")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(28.))
                            .rounded(px(4.))
                            .bg(rgb(p.bg_hover))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_properties(path.clone(), cx)
                                }),
                            )
                            .child("Propiedades"),
                    )
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child("Selecciona un elemento para ver sus detalles.")
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .w(px(280.))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_content))
            .border_l_1()
            .border_color(rgb(p.border))
            .children(children)
    }

    fn render_preview_pane(&self, _cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let entry = tab
            .visible
            .iter()
            .filter_map(|&ix| {
                let entry = &tab.entries[ix];
                if tab.selected.contains(&entry.path) {
                    Some(entry)
                } else {
                    None
                }
            })
            .next();
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .px_3()
                .flex_none()
                .border_b_1()
                .border_color(rgb(p.border))
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child("Vista previa")
                .into_any_element(),
        );
        if let Some(entry) = entry {
            let name = entry.name.clone();
            let kind = fs::type_label(entry).to_string();
            let size = if entry.is_dir() {
                "—".to_string()
            } else {
                fs::format_size(entry.size)
            };
            children.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w_full()
                            .h(px(160.))
                            .rounded(px(4.))
                            .bg(rgb(p.bg_hover))
                            .child(file_icon_sized(entry, p, 64.)),
                    )
                    .child(div().text_sm().child(name))
                    .child(detail_row("Tipo", kind, p))
                    .child(detail_row("Tamaño", size, p))
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child("Selecciona un elemento para ver la vista previa.")
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .w(px(320.))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_content))
            .border_l_1()
            .border_color(rgb(p.border))
            .children(children)
    }

    fn render_list_header(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let searching = self.tab().searching;
        let mut el = div()
            .flex()
            .items_center()
            .h(px(28.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border))
            .text_xs()
            .text_color(rgb(p.text_secondary))
            .child(self.header_cell("Nombre", SortKey::Name, None, false, cx));
        if searching {
            el = el.child(self.header_cell("Ubicación", SortKey::Name, Some(200.), false, cx));
        }
        el = el
            .child(self.header_cell(
                "Fecha de modificación",
                SortKey::Modified,
                Some(if searching { 140. } else { 170. }),
                false,
                cx,
            ))
            .child(self.header_cell(
                "Tipo",
                SortKey::Type,
                Some(if searching { 120. } else { 140. }),
                false,
                cx,
            ))
            .child(self.header_cell("Tamaño", SortKey::Size, Some(90.), true, cx));
        el
    }

    fn header_cell(
        &self,
        label: &'static str,
        key: SortKey,
        width: Option<f32>,
        right: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let tab = self.tab();
        let active = tab.sort_key == key;
        let mut el = div()
            .id(SharedString::from(format!("hdr-{label}")))
            .flex()
            .items_center()
            .gap_1()
            .h_full()
            .px_2()
            .flex_none()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.sort_by(key, cx)),
            );
        if let Some(width) = width {
            el = el.w(px(width));
        } else {
            el = el.flex_1().min_w_0();
        }
        if right {
            el = el.justify_end();
        }
        el = el.child(div().truncate().child(label));
        if active {
            el = el.child(icon(
                if tab.sort_asc {
                    "chevron_up"
                } else {
                    "chevron_down"
                },
                10.,
                p.text_secondary,
            ));
        }
        el
    }

    fn render_icon_cell(
        &self,
        visible_ix: usize,
        cell_w: f32,
        cell_h: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return div().id(("icon-cell", visible_ix));
        };
        let entry = &self.tab().entries[entry_ix];
        let selected = self.tab().selected.contains(&entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let cut = self.is_cut(&entry.path);
        let name = if !self.tab().show_extensions && !entry.is_dir() {
            display_name(&entry.name)
        } else {
            entry.name.clone()
        };
        let icon_size = match self.tab().view_mode {
            ViewMode::LargeIcons => 48.,
            ViewMode::MediumIcons => 32.,
            _ => 24.,
        };
        let icon_element = file_icon_sized(entry, p, icon_size);
        div()
            .id(("icon-cell", visible_ix))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .w(px(cell_w))
            .h(px(cell_h))
            .flex_none()
            .px_1()
            .rounded(px(4.))
            .when(selected, |el| el.bg(rgb(p.bg_selected)))
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
            .when(cut, |el| el.opacity(0.5))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.click_row(visible_ix, event, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.click_row(visible_ix, event, cx)
                }),
            )
            .child(icon_element)
            .when(renaming, |el| {
                el.child(rename_box(self.rename.as_ref().unwrap(), p))
            })
            .when(!renaming, |el| {
                el.child(div().w_full().text_center().truncate().child(name))
            })
    }

    fn render_list_row(&self, visible_ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return div().id(("list-row", visible_ix));
        };
        let entry = &self.tab().entries[entry_ix];
        let selected = self.tab().selected.contains(&entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let cut = self.is_cut(&entry.path);
        let name = if !self.tab().show_extensions && !entry.is_dir() {
            display_name(&entry.name)
        } else {
            entry.name.clone()
        };
        let size = if entry.is_dir() {
            String::new()
        } else {
            fs::format_size(entry.size)
        };
        let location = if self.tab().searching {
            entry.location.clone()
        } else {
            String::new()
        };
        let icon_element = file_icon_element(entry, p);
        let row_bg = if selected {
            rgb(p.bg_selected)
        } else {
            rgb(p.bg_content)
        };
        div()
            .id(("list-row", visible_ix))
            .flex()
            .items_center()
            .h(px(self.tab().view_mode.row_height()))
            .w_full()
            .flex_none()
            .bg(row_bg)
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
            .when(cut, |el| el.opacity(0.5))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.click_row(visible_ix, event, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.click_row(visible_ix, event, cx)
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .child(icon_element)
                    .when(renaming, |el| {
                        el.child(rename_box(self.rename.as_ref().unwrap(), p))
                    })
                    .when(!renaming, |el| {
                        el.child(div().flex_1().min_w_0().truncate().child(name))
                    })
                    .when(!location.is_empty(), |el| {
                        el.child(
                            div()
                                .w(px(180.))
                                .flex_none()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .child(location),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .pr_2()
                    .text_right()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(size),
            )
    }

    fn render_row(&self, visible_ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return div().id(("row", visible_ix));
        };
        let entry = &self.tab().entries[entry_ix];
        let selected = self.tab().selected.contains(&entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let cut = self.is_cut(&entry.path);
        let searching = self.tab().searching;
        let name = if !self.tab().show_extensions && !entry.is_dir() {
            display_name(&entry.name)
        } else {
            entry.name.clone()
        };
        let modified = entry.modified.map(fs::format_date).unwrap_or_default();
        let type_label = fs::type_label(entry);
        let size = if entry.is_dir() {
            String::new()
        } else {
            fs::format_size(entry.size)
        };
        let location = if searching {
            entry.location.clone()
        } else {
            String::new()
        };
        let icon_element = file_icon_element(entry, p);
        let row_bg = if selected {
            rgb(p.bg_selected)
        } else {
            rgb(p.bg_content)
        };
        div()
            .id(("row", visible_ix))
            .flex()
            .items_center()
            .h(px(32.))
            .w_full()
            .flex_none()
            .bg(row_bg)
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
            .when(cut, |el| el.opacity(0.5))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.click_row(visible_ix, event, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.click_row(visible_ix, event, cx)
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .child(icon_element)
                    .when(renaming, |el| {
                        el.child(rename_box(self.rename.as_ref().unwrap(), p))
                    })
                    .when(!renaming, |el| {
                        el.child(div().flex_1().min_w_0().truncate().child(name))
                    }),
            )
            .when(searching, |el| {
                el.child(
                    div()
                        .w(px(200.))
                        .flex_none()
                        .truncate()
                        .px_2()
                        .text_color(rgb(p.text_secondary))
                        .child(location),
                )
            })
            .child(
                div()
                    .w(px(if searching { 140. } else { 170. }))
                    .flex_none()
                    .truncate()
                    .text_color(rgb(p.text_secondary))
                    .child(modified),
            )
            .child(
                div()
                    .w(px(if searching { 120. } else { 140. }))
                    .flex_none()
                    .truncate()
                    .text_color(rgb(p.text_secondary))
                    .child(type_label),
            )
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .pr_2()
                    .text_right()
                    .text_color(rgb(p.text_secondary))
                    .child(size),
            )
    }

    fn render_statusbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let summary = self.status_summary();
        let view_mode = self.tab().view_mode;
        let progress = self.progress.as_ref().map(|op| {
            let ratio = if op.total > 0 {
                (op.done.min(op.total) as f32) / (op.total as f32)
            } else {
                0.0
            };
            (op.label.clone(), ratio)
        });
        let view_button = |mode: ViewMode, icon_name: &'static str, id: &'static str| {
            let active = view_mode == mode;
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .flex_none()
                .rounded(px(4.))
                .when(active, |el| el.bg(rgb(p.bg_hover)))
                .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.set_view_mode(mode, cx)),
                )
                .child(icon(icon_name, 14., p.icon))
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .h(px(28.))
            .flex_none()
            .px_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.bg))
            .text_xs()
            .text_color(rgb(p.text_secondary))
            .child(div().min_w_0().truncate().child(summary.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .when_some(progress, |el, (label, ratio)| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().truncate().child(label))
                                .child(
                                    div()
                                        .w(px(80.))
                                        .h(px(4.))
                                        .rounded(px(2.))
                                        .bg(rgb(p.border))
                                        .child(
                                            div()
                                                .h_full()
                                                .w(px(80. * ratio))
                                                .rounded(px(2.))
                                                .bg(rgb(p.accent)),
                                        ),
                                ),
                        )
                    })
                    .when_some(self.status.as_ref(), |el, status| {
                        el.child(div().max_w(px(260.)).truncate().child(status.clone()))
                    })
                    .child(view_button(
                        ViewMode::Details,
                        "text_description",
                        "view-details",
                    ))
                    .child(view_button(
                        ViewMode::LargeIcons,
                        "image",
                        "view-large-icons",
                    )),
            )
    }

    fn render_properties(&self, props: &PropertiesState, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let row = |label: &'static str, value: String| detail_row(label, value, p);
        let size = if props.loading {
            "Calculando…".to_string()
        } else {
            props
                .size
                .map(fs::format_size)
                .unwrap_or_else(|| "—".to_string())
        };
        let modified = props
            .modified
            .map(fs::format_date_full)
            .unwrap_or_else(|| "—".to_string());
        let created = props
            .created
            .map(fs::format_date_full)
            .unwrap_or_else(|| "—".to_string());
        let accessed = props
            .accessed
            .map(fs::format_date_full)
            .unwrap_or_else(|| "—".to_string());
        let mut content: Vec<AnyElement> = Vec::new();
        match props.tab {
            PropertiesTab::General => {
                content.push(row("Nombre", props.name.clone()).into_any_element());
                content.push(row("Tipo", props.kind.to_string()).into_any_element());
                content.push(row("Ubicación", props.location.clone()).into_any_element());
                content.push(row("Tamaño", size).into_any_element());
                if props.is_dir && !props.multiple {
                    let contains = match (props.items, props.files, props.folders) {
                        (Some(items), Some(files), Some(folders)) => {
                            format!("{items} elementos ({files} archivos, {folders} carpetas)")
                        }
                        _ if props.loading => "Calculando…".to_string(),
                        _ => "—".to_string(),
                    };
                    content.push(row("Contiene", contains).into_any_element());
                }
                if props.is_drive {
                    let free = props
                        .free_space
                        .map(fs::format_size)
                        .unwrap_or_else(|| "—".to_string());
                    let total = props
                        .total_space
                        .map(fs::format_size)
                        .unwrap_or_else(|| "—".to_string());
                    content.push(row("Espacio disponible", free).into_any_element());
                    content.push(row("Capacidad", total).into_any_element());
                }
                content.push(row("Creado", created).into_any_element());
                content.push(row("Modificado", modified).into_any_element());
                content.push(row("Accedido", accessed).into_any_element());
                if !props.multiple {
                    if !props.permissions.is_empty() {
                        content.push(
                            row(
                                "Permisos",
                                format!("{} ({})", props.permissions, props.permissions_octal),
                            )
                            .into_any_element(),
                        );
                    }
                    if !props.owner.is_empty() {
                        content.push(
                            row(
                                "Propietario",
                                format!("{} ({})", props.owner, props.owner_id),
                            )
                            .into_any_element(),
                        );
                    }
                    if !props.group.is_empty() {
                        content.push(
                            row("Grupo", format!("{} ({})", props.group, props.group_id))
                                .into_any_element(),
                        );
                    }
                }
            }
            PropertiesTab::Details => {
                content.push(row("Nombre", props.name.clone()).into_any_element());
                content.push(row("Tipo", props.kind.to_string()).into_any_element());
                content.push(
                    row("Ruta completa", props.path.display().to_string()).into_any_element(),
                );
                content.push(row("Ubicación", props.location.clone()).into_any_element());
                content.push(row("Tamaño", size).into_any_element());
                if let Some(bytes) = props.size {
                    content.push(
                        row("Tamaño en bytes", fs::format_size_grouped(bytes)).into_any_element(),
                    );
                }
                if props.is_dir && !props.multiple {
                    let contains = match (props.items, props.files, props.folders) {
                        (Some(items), Some(files), Some(folders)) => {
                            format!("{items} elementos ({files} archivos, {folders} carpetas)")
                        }
                        _ => "—".to_string(),
                    };
                    content.push(row("Contiene", contains).into_any_element());
                }
                content.push(row("Creado", created).into_any_element());
                content.push(row("Modificado", modified).into_any_element());
                content.push(row("Accedido", accessed).into_any_element());
                if !props.multiple {
                    content.push(row("Permisos", props.permissions.clone()).into_any_element());
                    content.push(
                        row("Permisos (octal)", props.permissions_octal.clone()).into_any_element(),
                    );
                    content.push(
                        row(
                            "Propietario",
                            format!("{} ({})", props.owner, props.owner_id),
                        )
                        .into_any_element(),
                    );
                    content.push(
                        row("Grupo", format!("{} ({})", props.group, props.group_id))
                            .into_any_element(),
                    );
                }
            }
        }
        if let Some(error) = props.error.as_ref() {
            content.push(
                div()
                    .pt_2()
                    .text_color(rgb(p.danger))
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        let tab_button = |tab: PropertiesTab, id: &'static str| {
            let active = props.tab == tab;
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(28.))
                .px_3()
                .rounded(px(4.))
                .when(active, |el| el.bg(rgb(p.bg_hover)))
                .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_properties_tab(tab, cx);
                    }),
                )
                .child(tab.label())
        };
        div()
            .id("props-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.properties = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("props-dialog")
                    .flex()
                    .flex_col()
                    .w(px(480.))
                    .rounded(px(8.))
                    .bg(rgb(p.bg_menu))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_md()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(40.))
                            .px_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child("Propiedades")
                            .child(
                                div()
                                    .id("props-close")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(24.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.bg_hover)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.properties = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon("dismiss", 12., p.icon_muted)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_3()
                            .pt_2()
                            .child(tab_button(PropertiesTab::General, "props-tab-general"))
                            .child(tab_button(PropertiesTab::Details, "props-tab-details")),
                    )
                    .child(
                        div()
                            .id("props-content")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_3()
                            .py_2()
                            .max_h(px(360.))
                            .overflow_y_scroll()
                            .children(content),
                    )
                    .child(
                        div().flex().justify_end().px_3().pb_3().child(
                            div()
                                .id("props-ok")
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(30.))
                                .px_4()
                                .rounded(px(4.))
                                .bg(rgb(p.accent))
                                .text_color(rgb(p.accent_text))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.9))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.properties = None;
                                        cx.notify();
                                    }),
                                )
                                .child("Aceptar"),
                        ),
                    ),
            )
    }

    fn render_open_with(&self, state: &OpenWithState, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let file_name = state
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| state.path.display().to_string());
        let mut children: Vec<AnyElement> = Vec::new();
        if state.loading {
            children.push(
                div()
                    .py_4()
                    .text_color(rgb(p.text_secondary))
                    .child("Buscando aplicaciones…")
                    .into_any_element(),
            );
        } else if let Some(error) = state.error.as_ref() {
            children.push(
                div()
                    .py_4()
                    .text_color(rgb(p.danger))
                    .child(error.clone())
                    .into_any_element(),
            );
        } else {
            for (ix, app) in state.apps.iter().enumerate() {
                let app_id = app.id.clone();
                let name = app.name.clone();
                let is_default = app.is_default;
                children.push(
                    div()
                        .id(("openwith-app", ix))
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(34.))
                        .px_2()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.choose_open_with(&app_id, cx);
                            }),
                        )
                        .child(icon("app_generic", 16., p.icon))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .when(is_default, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .child("Predeterminada"),
                            )
                        })
                        .into_any_element(),
                );
            }
        }
        div()
            .id("openwith-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
                    .id("openwith-dialog")
                    .flex()
                    .flex_col()
                    .w(px(420.))
                    .rounded(px(8.))
                    .bg(rgb(p.bg_menu))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_md()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(40.))
                            .px_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child("Abrir con")
                            .child(
                                div()
                                    .id("openwith-close")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(24.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.bg_hover)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open_with = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon("dismiss", 12., p.icon_muted)),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .pt_2()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(file_name),
                    )
                    .child(
                        div()
                            .id("openwith-list")
                            .flex()
                            .flex_col()
                            .px_2()
                            .py_2()
                            .max_h(px(280.))
                            .overflow_y_scroll()
                            .children(children),
                    )
                    .child(
                        div().flex().justify_end().px_3().pb_3().child(
                            div()
                                .id("openwith-cancel")
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(30.))
                                .px_4()
                                .rounded(px(4.))
                                .bg(rgb(p.bg_hover))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_with = None;
                                        cx.notify();
                                    }),
                                )
                                .child("Cancelar"),
                        ),
                    ),
            )
    }

    fn render_conflict(&self, dialog: &ConflictDialog, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let item = dialog.conflicts.get(dialog.index);
        let name = item
            .map(|item| {
                item.source
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| item.source.display().to_string())
            })
            .unwrap_or_default();
        let target = item
            .map(|item| item.target.display().to_string())
            .unwrap_or_else(|| dialog.dest_dir.display().to_string());
        let kind = if item.is_some_and(|item| item.is_dir) {
            "una carpeta llamada"
        } else {
            "un archivo llamado"
        };
        let count = dialog.conflicts.len();
        let index = (dialog.index + 1).min(count);
        let button =
            |label: &'static str, id: &'static str, policy: ConflictPolicy, accent: bool| {
                let mut el = div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(30.))
                    .px_3()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.resolve_conflict(policy, cx);
                        }),
                    )
                    .child(label);
                if accent {
                    el = el.bg(rgb(p.accent)).text_color(rgb(p.accent_text));
                } else {
                    el = el.bg(rgb(p.bg_hover));
                }
                el
            };
        div()
            .id("conflict-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
                    .id("conflict-dialog")
                    .flex()
                    .flex_col()
                    .w(px(460.))
                    .rounded(px(8.))
                    .bg(rgb(p.bg_menu))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_md()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(40.))
                            .px_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child("Conflicto al pegar")
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .child(format!("Conflicto {index} de {count}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .px_3()
                            .py_3()
                            .child(div().child(format!(
                                "Ya existe {kind} «{name}» en la carpeta de destino."
                            )))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .child(target),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .pb_2()
                            .child(button(
                                "Reemplazar",
                                "conflict-replace",
                                ConflictPolicy::Replace,
                                true,
                            ))
                            .child(button(
                                "Omitir",
                                "conflict-skip",
                                ConflictPolicy::Skip,
                                false,
                            ))
                            .child(button(
                                "Conservar ambos",
                                "conflict-keep-both",
                                ConflictPolicy::KeepBoth,
                                false,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .pb_3()
                            .child(
                                div()
                                    .id("conflict-apply-all")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_conflict_apply_all(cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(16.))
                                            .rounded(px(3.))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .when(dialog.apply_all, |el| {
                                                el.bg(rgb(p.accent)).child(icon(
                                                    "checkmark",
                                                    12.,
                                                    p.accent_text,
                                                ))
                                            }),
                                    )
                                    .child("Aplicar a todos"),
                            )
                            .child(
                                div()
                                    .id("conflict-cancel")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(30.))
                                    .px_3()
                                    .rounded(px(4.))
                                    .bg(rgb(p.bg_hover))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.cancel_conflict(cx);
                                        }),
                                    )
                                    .child("Cancelar"),
                            ),
                    ),
            )
    }

    fn render_confirm(&self, dialog: &ConfirmDialog, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id("confirm-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
                    .id("confirm-dialog")
                    .flex()
                    .flex_col()
                    .w(px(420.))
                    .rounded(px(8.))
                    .bg(rgb(p.bg_menu))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_md()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(40.))
                            .px_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(dialog.title.clone()),
                    )
                    .child(div().px_3().py_3().child(dialog.message.clone()))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .px_3()
                            .pb_3()
                            .child(
                                div()
                                    .id("confirm-cancel")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(30.))
                                    .px_4()
                                    .rounded(px(4.))
                                    .bg(rgb(p.bg_hover))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.cancel_confirm(cx);
                                        }),
                                    )
                                    .child("Cancelar"),
                            )
                            .child(
                                div()
                                    .id("confirm-ok")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(30.))
                                    .px_4()
                                    .rounded(px(4.))
                                    .bg(rgb(p.danger))
                                    .text_color(rgb(0xFFFFFF))
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.9))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.confirm_action(cx);
                                        }),
                                    )
                                    .child(dialog.confirm_label.clone()),
                            ),
                    ),
            )
    }

    fn render_menu(
        &self,
        menu: &Menu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let (menu_w, menu_h) = menu_size_estimate(menu);
        let pos = menu.resolved_position(window.viewport_size(), size(px(menu_w), px(menu_h)));
        let menu_x = f32::from(pos.x);
        let menu_y = f32::from(pos.y);
        let mut children: Vec<AnyElement> = Vec::new();
        let mut item_top = menu_y + 4.0;
        for (ix, item) in menu.items.iter().enumerate() {
            if item.separator_before && ix > 0 {
                children.push(
                    div()
                        .h(px(1.))
                        .mx_2()
                        .my_1()
                        .flex_none()
                        .bg(rgb(p.border))
                        .into_any_element(),
                );
                item_top += 9.0;
            }
            let action = item.action.clone();
            let enabled = item.enabled;
            let submenu = item.submenu.clone();
            let has_submenu = submenu.is_some();
            let mut row = div()
                .id(("menu-item", ix))
                .flex()
                .items_center()
                .gap_2()
                .h(px(32.))
                .mx_1()
                .px_2()
                .flex_none()
                .rounded(px(4.))
                .text_color(rgb(if enabled { p.text } else { p.text_disabled }));
            if enabled {
                row = row.cursor_pointer().hover(|s| s.bg(rgb(p.bg_menu_hover)));
                if let Some(submenu_items) = submenu {
                    let anchor = MenuAnchor {
                        left: px(menu_x),
                        right: px(menu_x + menu_w),
                        bottom: px(item_top - 4.0),
                        align_right: false,
                    };
                    row = row.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.menu = Some(Menu {
                                pos: point(px(0.), px(0.)),
                                items: submenu_items.clone(),
                                anchor: Some(anchor),
                                side: true,
                            });
                            cx.notify();
                        }),
                    );
                } else {
                    row = row.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.menu = None;
                            this.perform_action(action.clone(), window, cx);
                        }),
                    );
                }
            }
            if let Some(icon_name) = item.icon {
                row = row.child(icon(
                    icon_name,
                    16.,
                    if enabled { p.icon } else { p.text_disabled },
                ));
            } else {
                row = row.child(div().w(px(16.)).flex_none());
            }
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(item.label.clone()),
            );
            if item.checked {
                row = row.child(icon("checkmark", 14., p.accent));
            }
            if let Some(shortcut) = item.shortcut {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(shortcut),
                );
            }
            if has_submenu {
                row = row.child(icon("chevron_right", 12., p.text_secondary));
            }
            children.push(row.into_any_element());
            item_top += 32.0;
        }
        div()
            .id("context-menu")
            .absolute()
            .left(pos.x)
            .top(pos.y)
            .w(px(menu_w))
            .flex()
            .flex_col()
            .py_1()
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border))
            .rounded(px(8.))
            .shadow_md()
            .children(children)
    }
}

fn menu_size_estimate(menu: &Menu) -> (f32, f32) {
    let mut width = 220.0f32;
    let mut height = 8.0f32;
    for (ix, item) in menu.items.iter().enumerate() {
        let label_w = item.label.chars().count() as f32 * 7.2;
        let shortcut_w = item
            .shortcut
            .map(|shortcut| shortcut.chars().count() as f32 * 6.0 + 16.0)
            .unwrap_or(0.0);
        let row_w = 16.0
            + 16.0
            + 8.0
            + label_w
            + shortcut_w
            + if item.checked { 18.0 } else { 0.0 }
            + if item.submenu.is_some() { 16.0 } else { 0.0 }
            + 16.0;
        width = width.max(row_w);
        if item.separator_before && ix > 0 {
            height += 9.0;
        }
        height += 32.0;
    }
    (width.min(380.0), height)
}

impl Render for FileManagerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let radius = if self.composited { px(8.) } else { px(0.) };
        div()
            .id("root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.bg))
            .rounded(radius)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.on_key_down(event, window, cx)
            }))
            .font_family("Selawik")
            .text_sm()
            .text_color(rgb(p.text))
            .child(self.render_titlebar(window, cx))
            .child(self.render_addressbar(cx))
            .child(self.render_commandbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(self.render_content(window, cx)),
            )
            .child(self.render_statusbar(cx))
            .when_some(self.properties.as_ref(), |el, props| {
                el.child(self.render_properties(props, cx))
            })
            .when_some(self.open_with.as_ref(), |el, state| {
                el.child(self.render_open_with(state, cx))
            })
            .when_some(self.conflict.as_ref(), |el, dialog| {
                el.child(self.render_conflict(dialog, cx))
            })
            .when_some(self.confirm.as_ref(), |el, dialog| {
                el.child(self.render_confirm(dialog, cx))
            })
            .when_some(self.menu.as_ref(), |el, menu| {
                el.child(
                    div()
                        .id("menu-overlay")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.menu = None;
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, cx| {
                                this.menu = None;
                                cx.notify();
                            }),
                        ),
                )
                .child(self.render_menu(menu, window, cx))
            })
    }
}
