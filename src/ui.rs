use crate::app::{FileManagerApp, Menu, PathEdit, PropertiesState, ROW_HEIGHT, Tab};
use crate::fs::{self, Entry, SortKey};
use crate::places;
use crate::theme::Palette;
use gpui::prelude::*;
use gpui::*;
use std::path::{Path, PathBuf};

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

fn cmd_button(
    p: Palette,
    id: &'static str,
    label: &'static str,
    icon_name: &'static str,
    chevron: bool,
    enabled: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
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

fn tab_title(path: &Path) -> String {
    if path == places::home_dir() {
        return "Inicio".into();
    }
    if path == Path::new("/") {
        return "Sistema".into();
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string())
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
        div()
            .id(("tab", ix))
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select_tab(ix, cx);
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
                    .when_some(self.path_edit.as_ref(), |el, edit| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .child(edit.text.clone()),
                        )
                        .child(cursor_div(p))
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
                                        this.path_edit = Some(PathEdit {
                                            text: this.tab().path.display().to_string(),
                                        });
                                        this.search_active = false;
                                        this.menu = None;
                                        cx.notify();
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
            crumbs.push(("Sistema".into(), PathBuf::from("/")));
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
        div()
            .id("search-box")
            .flex()
            .items_center()
            .gap_1()
            .w(px(220.))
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
                        .child("Buscar"),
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
            .when(!tab.filter.is_empty(), |el| {
                el.child(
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
                                this.tab_mut().filter.clear();
                                let active = this.active;
                                this.rebuild_visible(active);
                                cx.notify();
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
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.open_new_menu(event.position, cx)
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
                cx.listener(|this, _, _, cx| this.copy_selection(true, cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-copy",
                "Copiar",
                "copy",
                false,
                has_sel,
                cx.listener(|this, _, _, cx| this.copy_selection(false, cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-paste",
                "Pegar",
                "clipboard_paste",
                false,
                has_clip,
                cx.listener(|this, _, _, cx| this.paste(cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-rename",
                "Renombrar",
                "rename",
                false,
                has_sel,
                cx.listener(|this, _, _, cx| this.begin_rename(cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-share",
                "Compartir",
                "share",
                false,
                has_sel,
                cx.listener(|this, _, _, cx| this.share_selection(cx)),
            ))
            .child(cmd_button(
                p,
                "cmd-delete",
                "Eliminar",
                "delete",
                false,
                has_sel,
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
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.open_sort_menu(event.position, cx)
                }),
            ))
            .child(cmd_button(
                p,
                "cmd-view",
                "Ver",
                "eye",
                true,
                true,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.open_view_menu(event.position, cx)
                }),
            ))
            .child(cmd_button(
                p,
                "cmd-more",
                "",
                "more_horizontal",
                false,
                true,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.open_more_menu(event.position, cx)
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
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.navigate_to(path.clone(), cx)),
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
        let (len, loading, error, empty, empty_text, offset, scroll) = {
            let tab = self.tab();
            let empty = tab.visible.is_empty() && !tab.loading && tab.error.is_none();
            let empty_text = if tab.filter.is_empty() {
                "Esta carpeta está vacía."
            } else {
                "No hay resultados."
            };
            (
                tab.visible.len(),
                tab.loading,
                tab.error.clone(),
                empty,
                empty_text,
                -f32::from(tab.scroll.offset().y),
                tab.scroll.clone(),
            )
        };
        let content_h = len as f32 * ROW_HEIGHT;
        let max_offset = (content_h - viewport_h).max(0.0);
        let offset = offset.clamp(0.0, max_offset);
        let first = if len == 0 {
            0
        } else {
            ((offset / ROW_HEIGHT).floor() as usize).min(len - 1)
        };
        let visible_count = (viewport_h / ROW_HEIGHT).ceil() as usize + 2;
        let end = (first + visible_count).min(len);
        let top = first as f32 * ROW_HEIGHT;
        let bottom = (len - end) as f32 * ROW_HEIGHT;
        let rows: Vec<AnyElement> = (first..end)
            .map(|ix| self.render_row(ix, cx).into_any_element())
            .collect();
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
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(p.bg_content))
            .child(self.render_list_header(cx))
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
                                        let rel = (f32::from(event.position.y) - 148.0)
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
            )
    }

    fn render_list_header(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .h(px(28.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border))
            .text_xs()
            .text_color(rgb(p.text_secondary))
            .child(self.header_cell("Nombre", SortKey::Name, None, false, cx))
            .child(self.header_cell(
                "Fecha de modificación",
                SortKey::Modified,
                Some(170.),
                false,
                cx,
            ))
            .child(self.header_cell("Tipo", SortKey::Type, Some(140.), false, cx))
            .child(self.header_cell("Tamaño", SortKey::Size, Some(90.), true, cx))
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

    fn render_row(&self, visible_ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return div().id(("row", visible_ix));
        };
        let entry = &self.tab().entries[entry_ix];
        let selected = self.tab().selected.contains(&entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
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
        let icon_element = file_icon_element(entry, p);
        let row_bg = if selected {
            rgb(p.bg_selected)
        } else {
            rgb(p.bg_content)
        };
        let rename_text = self
            .rename
            .as_ref()
            .map(|r| r.text.clone())
            .unwrap_or_default();
        div()
            .id(("row", visible_ix))
            .flex()
            .items_center()
            .h(px(32.))
            .w_full()
            .flex_none()
            .bg(row_bg)
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_hover))))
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
                        el.child(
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
                                .child(rename_text)
                                .child(cursor_div(p)),
                        )
                    })
                    .when(!renaming, |el| {
                        el.child(div().flex_1().min_w_0().truncate().child(name))
                    }),
            )
            .child(
                div()
                    .w(px(170.))
                    .flex_none()
                    .truncate()
                    .text_color(rgb(p.text_secondary))
                    .child(modified),
            )
            .child(
                div()
                    .w(px(140.))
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

    fn render_statusbar(&self) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let total = tab.visible.len();
        let selected = tab.selected.len();
        let mut text = if selected == 0 {
            format!(
                "{total} {}",
                if total == 1 { "elemento" } else { "elementos" }
            )
        } else if selected == 1 {
            "1 elemento seleccionado".to_string()
        } else {
            format!("{selected} elementos seleccionados")
        };
        if selected > 0 {
            let bytes: u64 = tab
                .selected
                .iter()
                .filter_map(|path| tab.entries.iter().find(|e| &e.path == path))
                .filter(|e| !e.is_dir())
                .map(|e| e.size)
                .sum();
            if bytes > 0 {
                text.push_str(&format!("  {} ", fs::format_size(bytes)));
            }
        }
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.))
            .flex_none()
            .px_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.bg))
            .text_xs()
            .text_color(rgb(p.text_secondary))
            .child(text)
            .when_some(self.status.as_ref(), |el, status| {
                el.child(div().truncate().child(status.clone()))
            })
    }

    fn render_properties(&self, props: &PropertiesState, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let row = |label: &'static str, value: String| {
            div()
                .flex()
                .gap_3()
                .py_1()
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .text_color(rgb(p.text_secondary))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(value))
        };
        let size = props
            .size
            .map(fs::format_size)
            .unwrap_or_else(|| "—".to_string());
        let modified = props
            .modified
            .map(fs::format_date)
            .unwrap_or_else(|| "—".to_string());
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
                    .w(px(440.))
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
                            .flex_col()
                            .px_3()
                            .py_2()
                            .child(row("Nombre", props.name.clone()))
                            .child(row("Tipo", props.kind.to_string()))
                            .child(row("Ubicación", props.location.clone()))
                            .child(row("Tamaño", size))
                            .child(row("Modificado", modified)),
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

    fn render_menu(&self, menu: &Menu, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let mut children: Vec<AnyElement> = Vec::new();
        for (ix, item) in menu.items.iter().enumerate() {
            if item.separator_before {
                children.push(
                    div()
                        .h(px(1.))
                        .mx_2()
                        .my_1()
                        .flex_none()
                        .bg(rgb(p.border))
                        .into_any_element(),
                );
            }
            let action = item.action.clone();
            let enabled = item.enabled;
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
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.menu = None;
                            this.perform_action(action.clone(), window, cx);
                        }),
                    );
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
            children.push(row.into_any_element());
        }
        div()
            .id("context-menu")
            .absolute()
            .left(menu.pos.x)
            .top(menu.pos.y)
            .flex()
            .flex_col()
            .py_1()
            .min_w(px(220.))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border))
            .rounded(px(8.))
            .shadow_md()
            .children(children)
    }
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
            .child(self.render_statusbar())
            .when_some(self.properties.as_ref(), |el, props| {
                el.child(self.render_properties(props, cx))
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
                .child(self.render_menu(menu, cx))
            })
    }
}
