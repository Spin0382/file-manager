use crate::app::{
    FileManagerApp, Menu, MenuAction, MenuAnchor, PathEdit, PropertiesState, ROW_HEIGHT, Tab,
};
use crate::fs::{self, Entry, SortKey};
use crate::places;
use crate::theme::Palette;
use gpui::prelude::*;
use gpui::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const TITLEBAR_H: f32 = 40.0;
const ADDRESSBAR_H: f32 = 46.0;
const COMMANDBAR_H: f32 = 50.0;
const LIST_HEADER_H: f32 = 32.0;
const STATUSBAR_H: f32 = 28.0;
const LIST_TOP: f32 = TITLEBAR_H + ADDRESSBAR_H + COMMANDBAR_H + LIST_HEADER_H;
const CHROME_H: f32 = LIST_TOP + STATUSBAR_H;
const SIDEBAR_W: f32 = 220.0;
const COL_MODIFIED_W: f32 = 170.0;
const COL_TYPE_W: f32 = 140.0;
const COL_SIZE_W: f32 = 90.0;
const TAB_H: f32 = 32.0;
const TAB_MAX_W: f32 = 200.0;
const TAB_MIN_W: f32 = 80.0;
const CONTROL_H: f32 = 30.0;
const CMD_BTN_H: f32 = 36.0;
const CAPTION_W: f32 = 46.0;
const CAPTION_H: f32 = 32.0;
const MENU_PAD: f32 = 4.0;
const MENU_ITEM_H: f32 = 32.0;
const MENU_SEP_H: f32 = 9.0;
const MENU_TOP_ROW_H: f32 = 65.0;
const MENU_QUICK_W: f32 = 60.0;

type BoundsCell = Rc<Cell<Bounds<Pixels>>>;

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
                .w(px(6.5))
                .h(px(3.5))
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
                .bg(rgb(p.folder_back)),
        )
        .child(
            div()
                .absolute()
                .left(px(1.))
                .top(px(5.))
                .w(px(14.))
                .h(px(9.))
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

fn vsep(p: Palette) -> Div {
    div()
        .w(px(1.))
        .h(px(20.))
        .mx(px(4.))
        .flex_none()
        .bg(rgb(p.separator))
}

fn place_icon_color(icon_name: &str, p: Palette) -> u32 {
    if p.dark {
        match icon_name {
            "home" => 0xF2B33D,
            "desktop" => 0x4CC2FF,
            "arrow_download" => 0x3FB950,
            "document" => 0x9AA0A6,
            "image" => 0x4CC2FF,
            "music_note_2" => 0xF472B6,
            "video" => 0xA78BFA,
            "delete" => 0x9AA0A6,
            "hard_drive" => 0x4CC2FF,
            _ => p.icon,
        }
    } else {
        match icon_name {
            "home" => 0xD99A2B,
            "desktop" => 0x0078D4,
            "arrow_download" => 0x107C10,
            "document" => 0x607D8B,
            "image" => 0x0078D4,
            "music_note_2" => 0xC239B3,
            "video" => 0x8764B8,
            "delete" => 0x5C6B7A,
            "hard_drive" => 0x0078D4,
            _ => p.icon,
        }
    }
}

fn menu_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(8.), rgba(0x00000059).into()).blur_radius(px(24.)),
        BoxShadow::new(px(0.), px(0.), rgba(0x00000026).into()).blur_radius(px(2.)),
    ]
}

fn dialog_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(16.), rgba(0x00000066).into()).blur_radius(px(40.)),
        BoxShadow::new(px(0.), px(0.), rgba(0x00000033).into()).blur_radius(px(2.)),
    ]
}

fn text_width(text: &str) -> f32 {
    text.chars().count() as f32 * 6.6
}

fn bounds_probe(cell: BoundsCell) -> Canvas<()> {
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn anchor_from(cell: &BoundsCell, align_right: bool) -> MenuAnchor {
    let bounds = cell.get();
    MenuAnchor {
        left: bounds.origin.x,
        right: bounds.origin.x + bounds.size.width,
        bottom: bounds.origin.y + bounds.size.height,
        align_right,
    }
}

fn cmd_icon_button(
    p: Palette,
    id: &'static str,
    icon_name: &'static str,
    enabled: bool,
    bounds: Option<BoundsCell>,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(px(CMD_BTN_H))
        .flex_none()
        .rounded(px(4.))
        .child(icon(
            icon_name,
            16.,
            if enabled { p.icon } else { p.text_disabled },
        ));
    if let Some(cell) = bounds {
        el = el.child(bounds_probe(cell));
    }
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_hover)))
            .active(|s| s.bg(rgb(p.bg_pressed)))
            .on_mouse_down(MouseButton::Left, on_down);
    }
    el
}

struct CmdLabel {
    label: &'static str,
    icon: &'static str,
    chevron: bool,
}

fn cmd_labeled_button(
    p: Palette,
    id: &'static str,
    spec: CmdLabel,
    enabled: bool,
    bounds: Option<BoundsCell>,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .h(px(CMD_BTN_H))
        .flex_none()
        .rounded(px(4.))
        .text_color(rgb(if enabled { p.text } else { p.text_disabled }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h_full()
                .px(px(8.))
                .child(icon(
                    spec.icon,
                    16.,
                    if enabled { p.icon } else { p.text_disabled },
                ))
                .child(div().whitespace_nowrap().child(spec.label))
                .when(spec.chevron, |el| {
                    el.child(icon(
                        "chevron_down",
                        10.,
                        if enabled {
                            p.icon_muted
                        } else {
                            p.text_disabled
                        },
                    ))
                }),
        );
    if let Some(cell) = bounds {
        el = el.child(bounds_probe(cell));
    }
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_hover)))
            .active(|s| s.bg(rgb(p.bg_pressed)))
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
        .size(px(32.))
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
            .active(|s| s.bg(rgb(p.bg_pressed)))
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

fn is_quick_action(action: &MenuAction) -> bool {
    matches!(
        action,
        MenuAction::Cut
            | MenuAction::Copy
            | MenuAction::Rename
            | MenuAction::Share
            | MenuAction::Delete
    )
}

fn same_action(a: &MenuAction, b: &MenuAction) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn quick_action_meta(action: &MenuAction) -> Option<(&'static str, &'static str)> {
    match action {
        MenuAction::Cut => Some(("cut", "Cortar")),
        MenuAction::Copy => Some(("copy", "Copiar")),
        MenuAction::Rename => Some(("rename", "Renombrar")),
        MenuAction::Share => Some(("share", "Compartir")),
        MenuAction::Delete => Some(("delete", "Eliminar")),
        _ => None,
    }
}

fn menu_has_top_row(menu: &Menu) -> bool {
    menu.items.iter().any(|item| is_quick_action(&item.action))
}

fn menu_size(menu: &Menu) -> (f32, f32) {
    let top = menu_has_top_row(menu);
    let mut width: f32 = if top {
        5.0 * MENU_QUICK_W + 16.0
    } else {
        220.0
    };
    let mut height = MENU_PAD * 2.0 + if top { MENU_TOP_ROW_H } else { 0.0 };
    let mut count = 0;
    for item in &menu.items {
        if top && is_quick_action(&item.action) {
            continue;
        }
        let label_w = text_width(&item.label);
        let shortcut_w = item.shortcut.map(text_width).unwrap_or(0.0);
        let row_w = 8.0
            + 16.0
            + 10.0
            + label_w
            + if shortcut_w > 0.0 {
                24.0 + shortcut_w
            } else {
                0.0
            }
            + 12.0
            + 8.0;
        width = width.max(row_w);
        if item.separator_before && count > 0 {
            height += MENU_SEP_H;
        }
        height += MENU_ITEM_H;
        count += 1;
    }
    (width.clamp(220.0, 360.0), height)
}

impl FileManagerApp {
    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let maximized = window.is_maximized();
        let win_w = f32::from(window.viewport_size().width);
        let n = self.tabs.len().max(1) as f32;
        let avail = (win_w - CAPTION_W * 3.0 - 8.0 - 36.0 - (n - 1.0) * 4.0).max(120.0);
        let tab_w = (avail / n).clamp(TAB_MIN_W, TAB_MAX_W);
        div()
            .flex()
            .items_center()
            .h(px(TITLEBAR_H))
            .flex_none()
            .bg(rgb(p.bg))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl(px(4.))
                    .overflow_hidden()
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
                            .map(|(ix, tab)| self.render_tab(ix, tab, tab_w, cx)),
                    )
                    .child(
                        div()
                            .id("new-tab")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(32.))
                            .flex_none()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.bg_hover)))
                            .active(|s| s.bg(rgb(p.bg_pressed)))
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

    fn render_tab(
        &self,
        ix: usize,
        tab: &Tab,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let active = ix == self.active;
        let title = tab_title(&tab.path);
        let is_home = tab.path == places::home_dir();
        let group = SharedString::from(format!("tab-{ix}"));
        div()
            .id(("tab", ix))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(TAB_H))
            .w(px(width))
            .flex_none()
            .px(px(8.))
            .rounded(px(8.))
            .when(active, |el| {
                el.bg(rgb(p.bg_tab_active))
                    .when(!p.dark, |el| el.border_1().border_color(rgb(p.border)))
            })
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
                icon("home", 16., place_icon_color("home", p)).into_any_element()
            } else {
                folder_icon(p).into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(if active { p.text } else { p.text_secondary }))
                    .child(title),
            )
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
                    .hover(|s| s.bg(rgb(p.bg_pressed)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(ix, window, cx);
                        }),
                    )
                    .child(
                        icon("dismiss", 12., p.icon_muted)
                            .group_hover(group, |s| s.text_color(rgb(p.text))),
                    ),
            )
    }

    fn render_window_controls(&self, maximized: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .h_full()
            .flex_none()
            .child(self.caption_button(
                "win-min",
                "subtract",
                false,
                cx.listener(|_, _, window, cx| {
                    cx.stop_propagation();
                    window.minimize_window();
                }),
            ))
            .child(self.caption_button(
                "win-max",
                if maximized {
                    "square_multiple"
                } else {
                    "maximize"
                },
                false,
                cx.listener(|_, _, window, cx| {
                    cx.stop_propagation();
                    window.zoom_window();
                }),
            ))
            .child(self.caption_button(
                "win-close",
                "dismiss",
                true,
                cx.listener(|_, _, window, cx| {
                    cx.stop_propagation();
                    window.remove_window();
                }),
            ))
    }

    fn caption_button(
        &self,
        id: &'static str,
        icon_name: &'static str,
        close: bool,
        on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let p = self.palette;
        let group = SharedString::from(format!("{id}-group"));
        let el = div()
            .id(id)
            .group(group.clone())
            .flex()
            .items_center()
            .justify_center()
            .w(px(CAPTION_W))
            .h(px(CAPTION_H))
            .flex_none()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, on_down);
        if close {
            el.hover(|s| s.bg(rgb(p.close_hover)))
                .active(|s| s.bg(rgb(0xB32A1C)))
                .child(
                    icon(icon_name, 12., p.icon)
                        .group_hover(group, |s| s.text_color(rgb(0xFFFFFF))),
                )
        } else {
            el.hover(|s| s.bg(rgb(p.bg_hover)))
                .active(|s| s.bg(rgb(p.bg_pressed)))
                .child(icon(icon_name, 12., p.icon))
        }
    }

    fn render_addressbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let can_back = tab.history_pos > 0;
        let can_fwd = tab.history_pos + 1 < tab.history.len();
        let can_up = tab.path.parent().is_some();
        let editing = self.path_edit.is_some();
        let mut address = div()
            .id("address-bar")
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(CONTROL_H))
            .px(px(4.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(if editing { p.accent } else { p.border_input }))
            .cursor_text()
            .when(!editing, |el| el.hover(|s| s.bg(rgb(p.bg_input_hover))))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.path_edit.is_none() {
                        this.path_edit = Some(PathEdit {
                            text: this.tab().path.display().to_string(),
                        });
                    }
                    this.search_active = false;
                    this.menu = None;
                    cx.notify();
                }),
            );
        if editing {
            let text = self
                .path_edit
                .as_ref()
                .map(|edit| edit.text.clone())
                .unwrap_or_default();
            address = address.child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .px(px(4.))
                    .child(text)
                    .child(cursor_div(p)),
            );
        } else {
            address = address.child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .children(self.breadcrumbs(cx)),
            );
        }
        if editing {
            address = address.child(
                div()
                    .absolute()
                    .left(px(6.))
                    .right(px(6.))
                    .bottom(px(0.5))
                    .h(px(2.))
                    .rounded(px(1.))
                    .bg(rgb(p.accent)),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(ADDRESSBAR_H))
            .flex_none()
            .px(px(8.))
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
            .child(address)
            .child(self.render_searchbox(cx))
    }

    fn breadcrumbs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let path = &self.tab().path;
        let home = places::home_dir();
        let mut crumbs: Vec<(Option<&'static str>, String, PathBuf)> = Vec::new();
        if path == &home {
            crumbs.push((Some("home"), String::new(), home.clone()));
            crumbs.push((None, "Inicio".into(), home.clone()));
        } else if let Ok(rest) = path.strip_prefix(&home) {
            crumbs.push((Some("home"), String::new(), home.clone()));
            let mut acc = home.clone();
            for comp in rest.components() {
                acc.push(comp.as_os_str());
                crumbs.push((
                    None,
                    comp.as_os_str().to_string_lossy().into_owned(),
                    acc.clone(),
                ));
            }
        } else {
            crumbs.push((Some("hard_drive"), String::new(), PathBuf::from("/")));
            crumbs.push((None, "Sistema".into(), PathBuf::from("/")));
            let mut acc = PathBuf::from("/");
            for comp in path.components().skip(1) {
                acc.push(comp.as_os_str());
                crumbs.push((
                    None,
                    comp.as_os_str().to_string_lossy().into_owned(),
                    acc.clone(),
                ));
            }
        }
        let last_ix = crumbs.len().saturating_sub(1);
        let mut out: Vec<AnyElement> = Vec::new();
        for (i, (icon_name, label, crumb_path)) in crumbs.into_iter().enumerate() {
            if i > 0 {
                out.push(icon("chevron_right", 12., p.text_tertiary).into_any_element());
            }
            let target = crumb_path.clone();
            let is_last = i == last_ix;
            let mut crumb = div()
                .id(SharedString::from(format!(
                    "crumb-{i}-{}",
                    target.display()
                )))
                .flex()
                .items_center()
                .justify_center()
                .h(px(24.))
                .px(px(6.))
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
                );
            if let Some(icon_name) = icon_name {
                crumb = crumb.child(icon(icon_name, 16., p.icon));
            } else {
                crumb = crumb
                    .when(is_last, |el| el.font_weight(FontWeight::MEDIUM))
                    .child(div().whitespace_nowrap().child(label));
            }
            out.push(crumb.into_any_element());
        }
        out
    }

    fn render_searchbox(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let tab = self.tab();
        let active = self.search_active;
        div()
            .id("search-box")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .w(px(220.))
            .flex_none()
            .h(px(CONTROL_H))
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(if active { p.accent } else { p.border_input }))
            .cursor_text()
            .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_input_hover))))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search_active = true;
                    this.path_edit = None;
                    this.menu = None;
                    cx.notify();
                }),
            )
            .when(active, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .right(px(6.))
                        .bottom(px(0.5))
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(rgb(p.accent)),
                )
            })
            .child(icon("search", 14., p.icon_muted))
            .when(tab.filter.is_empty(), |el| {
                el.when(active, |el| el.child(cursor_div(p))).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(p.text_tertiary))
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
                .when(active, |el| el.child(cursor_div(p)))
            })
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

        let new_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let sort_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let view_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let more_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let new_cell = new_bounds.clone();
        let sort_cell = sort_bounds.clone();
        let view_cell = view_bounds.clone();
        let more_cell = more_bounds.clone();

        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .h(px(COMMANDBAR_H))
            .flex_none()
            .px(px(8.))
            .bg(rgb(p.bg_content))
            .child(cmd_labeled_button(
                p,
                "cmd-new",
                CmdLabel {
                    label: "Nuevo",
                    icon: "add_circle",
                    chevron: true,
                },
                true,
                Some(new_bounds),
                cx.listener(move |this, _, _, cx| {
                    let anchor = anchor_from(&new_cell, false);
                    this.open_new_menu(anchor, cx);
                }),
            ))
            .child(vsep(p))
            .child(cmd_icon_button(
                p,
                "cmd-cut",
                "cut",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.copy_selection(true, cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-copy",
                "copy",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.copy_selection(false, cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-paste",
                "clipboard_paste",
                has_clip,
                None,
                cx.listener(|this, _, _, cx| this.paste(cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-rename",
                "rename",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.begin_rename(cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-share",
                "share",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.share_selection(cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-delete",
                "delete",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.delete_selection(cx)),
            ))
            .child(vsep(p))
            .child(cmd_labeled_button(
                p,
                "cmd-sort",
                CmdLabel {
                    label: "Ordenar",
                    icon: "arrow_sort",
                    chevron: true,
                },
                true,
                Some(sort_bounds),
                cx.listener(move |this, _, _, cx| {
                    let anchor = anchor_from(&sort_cell, false);
                    this.open_sort_menu(anchor, cx);
                }),
            ))
            .child(cmd_labeled_button(
                p,
                "cmd-view",
                CmdLabel {
                    label: "Ver",
                    icon: "view_list",
                    chevron: true,
                },
                true,
                Some(view_bounds),
                cx.listener(move |this, _, _, cx| {
                    let anchor = anchor_from(&view_cell, false);
                    this.open_view_menu(anchor, cx);
                }),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-more",
                "more_horizontal",
                true,
                Some(more_bounds),
                cx.listener(move |this, _, _, cx| {
                    let anchor = anchor_from(&more_cell, true);
                    this.open_more_menu(anchor, cx);
                }),
            ))
            .child(div().flex_1())
            .child(cmd_labeled_button(
                p,
                "cmd-details",
                CmdLabel {
                    label: "Detalles",
                    icon: "panel_right",
                    chevron: false,
                },
                true,
                None,
                cx.listener(|this, _, _, cx| {
                    let selected = this.selected_paths();
                    let target = if selected.len() == 1 {
                        selected[0].clone()
                    } else {
                        this.tab().path.clone()
                    };
                    this.open_properties(target, cx);
                }),
            ))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let current = self.tab().path.clone();
        div()
            .flex()
            .flex_col()
            .w(px(SIDEBAR_W))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_sidebar))
            .border_r_1()
            .border_color(rgb(p.separator))
            .py(px(4.))
            .overflow_y_hidden()
            .children(self.places.iter().enumerate().flat_map(|(ix, place)| {
                let active = current == place.path;
                let path = place.path.clone();
                let mut items: Vec<AnyElement> = Vec::new();
                if ix == 1 || ix == 7 {
                    items.push(
                        div()
                            .h(px(1.))
                            .mx(px(12.))
                            .my(px(4.))
                            .flex_none()
                            .bg(rgb(p.separator))
                            .into_any_element(),
                    );
                }
                let icon_color = place_icon_color(place.icon, p);
                items.push(
                    div()
                        .id(("place", ix))
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(32.))
                        .mx(px(4.))
                        .px(px(8.))
                        .flex_none()
                        .rounded(px(4.))
                        .when(active, |el| el.bg(rgb(p.bg_sidebar_selected)))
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
                                    .left(px(-4.))
                                    .top(px(8.))
                                    .w(px(3.))
                                    .h(px(16.))
                                    .rounded(px(2.))
                                    .bg(rgb(p.accent)),
                            )
                        })
                        .child(icon(place.icon, 16., icon_color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(place.label.clone()),
                        )
                        .into_any_element(),
                );
                items
            }))
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let viewport_h = (f32::from(window.viewport_size().height) - CHROME_H).max(32.0);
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
                                        let rel = (f32::from(event.position.y) - LIST_TOP)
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
                                        .id("list-scrollbar-thumb")
                                        .absolute()
                                        .left(px(1.))
                                        .top(px(thumb_top))
                                        .w(px(6.))
                                        .h(px(thumb_h))
                                        .rounded(px(3.))
                                        .bg(rgb(p.scrollbar))
                                        .hover(|s| s.bg(rgb(p.scrollbar_hover))),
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
            .h(px(LIST_HEADER_H))
            .flex_none()
            .bg(rgb(p.bg_content))
            .text_color(rgb(p.text_secondary))
            .child(self.header_cell("Nombre", SortKey::Name, None, false, cx))
            .child(self.header_cell(
                "Fecha de modificación",
                SortKey::Modified,
                Some(COL_MODIFIED_W),
                false,
                cx,
            ))
            .child(self.header_cell("Tipo", SortKey::Type, Some(COL_TYPE_W), false, cx))
            .child(self.header_cell("Tamaño", SortKey::Size, Some(COL_SIZE_W), true, cx))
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
            .relative()
            .flex()
            .items_center()
            .gap(px(4.))
            .h_full()
            .px(px(8.))
            .flex_none()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_row_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.sort_by(key, cx)),
            );
        if let Some(width) = width {
            el = el.w(px(width));
        } else {
            el = el.flex_1().min_w_0().pl(px(12.));
        }
        if right {
            el = el.justify_end().pr(px(12.));
        }
        if active {
            el = el.child(
                div()
                    .absolute()
                    .top(px(1.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(icon(
                        if tab.sort_asc {
                            "chevron_up"
                        } else {
                            "chevron_down"
                        },
                        10.,
                        p.text_secondary,
                    )),
            );
        }
        el = el.child(div().truncate().child(label));
        if width.is_some() {
            el = el.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(8.))
                    .w(px(1.))
                    .h(px(16.))
                    .bg(rgb(p.separator)),
            );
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
        let rename_text = self
            .rename
            .as_ref()
            .map(|r| r.text.clone())
            .unwrap_or_default();
        div()
            .id(("row", visible_ix))
            .relative()
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex_none()
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_row_hover))))
            .when(selected, |el| {
                el.child(
                    div()
                        .id(("row-selection", visible_ix))
                        .absolute()
                        .left(px(4.))
                        .right(px(4.))
                        .top(px(1.))
                        .bottom(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(p.bg_selected))
                        .border_1()
                        .border_color(rgb(p.border_selected))
                        .hover(|s| s.bg(rgb(p.bg_selected_hover))),
                )
            })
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
                    .gap(px(10.))
                    .flex_1()
                    .min_w_0()
                    .pl(px(12.))
                    .pr(px(8.))
                    .child(icon_element)
                    .when(renaming, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .h(px(24.))
                                .px(px(4.))
                                .bg(rgb(p.bg_input))
                                .border_1()
                                .border_color(rgb(p.accent))
                                .rounded(px(4.))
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
                    .w(px(COL_MODIFIED_W))
                    .flex_none()
                    .px(px(8.))
                    .truncate()
                    .text_color(rgb(p.text_secondary))
                    .child(modified),
            )
            .child(
                div()
                    .w(px(COL_TYPE_W))
                    .flex_none()
                    .px(px(8.))
                    .truncate()
                    .text_color(rgb(p.text_secondary))
                    .child(type_label),
            )
            .child(
                div()
                    .w(px(COL_SIZE_W))
                    .flex_none()
                    .px(px(8.))
                    .pr(px(12.))
                    .text_right()
                    .text_color(rgb(p.text_secondary))
                    .child(size),
            )
    }

    fn render_statusbar(&self, cx: &mut Context<Self>) -> Div {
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
                text.push_str(&format!("  |  {}", fs::format_size(bytes)));
            }
        }
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(STATUSBAR_H))
            .flex_none()
            .px(px(12.))
            .bg(rgb(p.bg_content))
            .text_color(rgb(p.text_secondary))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().truncate().child(text))
                    .when_some(self.status.as_ref(), |el, status| {
                        el.child(
                            div()
                                .truncate()
                                .text_color(rgb(p.text_tertiary))
                                .child(status.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_none()
                    .child(
                        div()
                            .id("view-details")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .rounded(px(4.))
                            .bg(rgb(p.bg_hover))
                            .border_1()
                            .border_color(rgb(p.border))
                            .child(icon("view_list", 14., p.icon)),
                    )
                    .child(
                        div()
                            .id("view-grid")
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
                                    this.status = Some(
                                        "La vista de cuadrícula aún no está disponible".into(),
                                    );
                                    cx.notify();
                                }),
                            )
                            .child(icon("grid", 14., p.icon_muted)),
                    ),
            )
    }

    fn render_properties(&self, props: &PropertiesState, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let row = |label: &'static str, value: String| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .py(px(6.))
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
            .bg(rgba(if p.dark { 0x00000073 } else { 0x0000004D }))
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
                    .shadow(dialog_shadow())
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(44.))
                            .px(px(16.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Propiedades"),
                            )
                            .child(
                                div()
                                    .id("props-close")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.bg_menu_hover)))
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
                            .px(px(16.))
                            .pb(px(8.))
                            .child(row("Nombre", props.name.clone()))
                            .child(row("Tipo", props.kind.to_string()))
                            .child(row("Ubicación", props.location.clone()))
                            .child(row("Tamaño", size))
                            .child(row("Modificado", modified)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .px(px(16.))
                            .py(px(12.))
                            .child(
                                div()
                                    .id("props-cancel")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(32.))
                                    .px(px(16.))
                                    .rounded(px(4.))
                                    .bg(rgb(p.bg_input))
                                    .border_1()
                                    .border_color(rgb(p.border_strong))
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
                                    .child("Cancelar"),
                            )
                            .child(
                                div()
                                    .id("props-ok")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(32.))
                                    .px(px(16.))
                                    .rounded(px(4.))
                                    .bg(rgb(p.accent))
                                    .text_color(rgb(p.accent_text))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.accent_hover)))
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

    fn render_menu(
        &self,
        menu: &Menu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let top = menu_has_top_row(menu);
        let (width, height) = menu_size(menu);
        let win_w = f32::from(window.viewport_size().width);
        let win_h = f32::from(window.viewport_size().height);
        let (mut x, mut y) = match menu.anchor {
            Some(anchor) => {
                let x = if anchor.align_right {
                    f32::from(anchor.right) - width
                } else {
                    f32::from(anchor.left)
                };
                (x, f32::from(anchor.bottom) + 4.0)
            }
            None => (f32::from(menu.pos.x), f32::from(menu.pos.y)),
        };
        if x + width > win_w - 8.0 {
            x = win_w - width - 8.0;
        }
        if x < 8.0 {
            x = 8.0;
        }
        if y + height > win_h - 8.0 {
            y = match menu.anchor {
                Some(anchor) => f32::from(anchor.bottom) - CMD_BTN_H - 4.0 - height,
                None => f32::from(menu.pos.y) - height,
            };
        }
        if y < 8.0 {
            y = 8.0;
        }
        let mut children: Vec<AnyElement> = Vec::new();
        if top {
            let mut row = div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(56.))
                .my(px(2.))
                .px(px(4.));
            for action in [
                MenuAction::Cut,
                MenuAction::Copy,
                MenuAction::Rename,
                MenuAction::Share,
                MenuAction::Delete,
            ] {
                let Some((icon_name, label)) = quick_action_meta(&action) else {
                    continue;
                };
                let item = menu
                    .items
                    .iter()
                    .find(|it| same_action(&it.action, &action));
                let enabled = item.map(|it| it.enabled).unwrap_or(false);
                let act = item.map(|it| it.action.clone());
                let mut btn = div()
                    .id(SharedString::from(format!("quick-{label}")))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .w(px(MENU_QUICK_W))
                    .h(px(56.))
                    .flex_none()
                    .rounded(px(4.))
                    .text_color(rgb(if enabled { p.text } else { p.text_disabled }))
                    .child(icon(
                        icon_name,
                        18.,
                        if enabled { p.icon } else { p.text_disabled },
                    ))
                    .child(div().text_size(px(11.)).whitespace_nowrap().child(label));
                if enabled && let Some(act) = act {
                    btn = btn
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.menu = None;
                                this.perform_action(act.clone(), window, cx);
                            }),
                        );
                }
                row = row.child(btn);
            }
            children.push(row.into_any_element());
            children.push(
                div()
                    .h(px(1.))
                    .mx(px(8.))
                    .my(px(2.))
                    .flex_none()
                    .bg(rgb(p.separator))
                    .into_any_element(),
            );
        }
        let mut count = 0;
        for (ix, item) in menu.items.iter().enumerate() {
            if top && is_quick_action(&item.action) {
                continue;
            }
            if item.separator_before && count > 0 {
                children.push(
                    div()
                        .h(px(1.))
                        .mx(px(8.))
                        .my(px(4.))
                        .flex_none()
                        .bg(rgb(p.separator))
                        .into_any_element(),
                );
            }
            count += 1;
            let action = item.action.clone();
            let enabled = item.enabled;
            let mut row = div()
                .id(("menu-item", ix))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(MENU_ITEM_H))
                .mx(px(4.))
                .px(px(8.))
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
                        .flex_none()
                        .text_color(rgb(p.text_tertiary))
                        .child(shortcut),
                );
            }
            children.push(row.into_any_element());
        }
        div()
            .id("context-menu")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .flex()
            .flex_col()
            .py(px(MENU_PAD))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border))
            .rounded(px(8.))
            .shadow(menu_shadow())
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
            .text_xs()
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
