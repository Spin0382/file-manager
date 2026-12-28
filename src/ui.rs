use crate::app::{
    ConfirmDialog, ConflictDialog, FileManagerApp, Menu, MenuAction, MenuAnchor, OpenWithState,
    PropertiesState, PropertiesTab, ROW_HEIGHT, RenameState, Tab, ViewMode, is_quick_action,
};
use crate::fs::{self, Entry, SortKey};
use crate::ops::ConflictPolicy;
use crate::places::{self, PlaceKind};
use crate::theme::Palette;
use gpui::prelude::*;
use gpui::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const TITLEBAR_H: f32 = 40.0;
const ADDRESSBAR_H: f32 = 48.0;
const COMMANDBAR_H: f32 = 48.0;
const LIST_HEADER_H: f32 = 28.0;
const STATUSBAR_H: f32 = 28.0;
const LIST_TOP: f32 = TITLEBAR_H + ADDRESSBAR_H + COMMANDBAR_H + LIST_HEADER_H;
const SIDEBAR_W: f32 = 240.0;
const DETAILS_PANE_W: f32 = 280.0;
const PREVIEW_PANE_W: f32 = 320.0;
const COL_LOCATION_W: f32 = 200.0;
const COL_MODIFIED_W: f32 = 150.0;
const COL_TYPE_W: f32 = 124.0;
const COL_SIZE_W: f32 = 80.0;
const TAB_H: f32 = 30.0;
const TAB_MAX_W: f32 = 240.0;
const TAB_MIN_W: f32 = 140.0;
const CONTROL_H: f32 = 28.0;
const CMD_BTN_H: f32 = 36.0;
const NAV_BTN: f32 = 40.0;
const CAPTION_W: f32 = 46.0;
const CAPTION_H: f32 = 32.0;
const MENU_PAD: f32 = 4.0;
const MENU_ITEM_H: f32 = 32.0;
const MENU_SEP_H: f32 = 9.0;
const MENU_TOP_ROW_H: f32 = 65.0;
const MENU_QUICK_W: f32 = 56.0;
const MENU_MIN_W: f32 = 300.0;
const MENU_DEFAULT_W: f32 = 310.0;
const MENU_MAX_W: f32 = 380.0;

type BoundsCell = Rc<Cell<Bounds<Pixels>>>;

struct TooltipView {
    text: SharedString,
    palette: Palette,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border_menu))
            .font_family("Selawik")
            .text_xs()
            .text_color(rgb(p.text))
            .child(self.text.clone())
    }
}

fn tooltip(text: &'static str, p: Palette) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        cx.new(|_| TooltipView {
            text: SharedString::from(text),
            palette: p,
        })
        .into()
    }
}

fn tooltip_dyn(text: String, p: Palette) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        cx.new(|_| TooltipView {
            text: SharedString::from(text.clone()),
            palette: p,
        })
        .into()
    }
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

fn file_icon_sized(entry: &Entry, p: Palette, size: f32) -> AnyElement {
    if entry.is_dir() {
        icon("folder", size, p.folder_front).into_any_element()
    } else {
        icon(fs::file_icon(entry), size, fs::file_icon_color(entry, p)).into_any_element()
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

fn format_size_es(bytes: u64) -> String {
    fs::format_size(bytes).replace('.', ",")
}

fn place_label(label: &str) -> String {
    match label {
        "Sistema" => "Este equipo".into(),
        "Papelera" => "Papelera de reciclaje".into(),
        other => other.to_string(),
    }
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
            "checkmark_circle" => 0x60CDFF,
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
            "checkmark_circle" => 0x0078D4,
            _ => p.icon,
        }
    }
}

fn menu_shadow(p: Palette) -> Vec<BoxShadow> {
    let alpha = if p.dark { 0x42 } else { 0x24 };
    vec![BoxShadow::new(px(0.), px(8.), rgba(alpha).into()).blur_radius(px(16.))]
}

fn dialog_shadow(p: Palette) -> Vec<BoxShadow> {
    let alpha = if p.dark { 0x5E } else { 0x30 };
    vec![
        BoxShadow::new(px(0.), px(32.), rgba(alpha).into()).blur_radius(px(64.)),
        BoxShadow::new(px(0.), px(2.), rgba(alpha / 2).into()).blur_radius(px(21.)),
    ]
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
    tip: &'static str,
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
        .tooltip(tooltip(tip, p))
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
            .hover(|s| s.bg(rgb(p.bg_button_hover)))
            .active(|s| s.bg(rgb(p.bg_button_pressed)))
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
                        12.,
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
            .hover(|s| s.bg(rgb(p.bg_button_hover)))
            .active(|s| s.bg(rgb(p.bg_button_pressed)))
            .on_mouse_down(MouseButton::Left, on_down);
    }
    el
}

fn nav_button(
    p: Palette,
    id: &'static str,
    icon_name: &'static str,
    tip: &'static str,
    enabled: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(NAV_BTN))
        .flex_none()
        .rounded(px(4.))
        .tooltip(tooltip(tip, p))
        .child(icon(
            icon_name,
            16.,
            if enabled { p.icon } else { p.text_disabled },
        ));
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_button_hover)))
            .active(|s| s.bg(rgb(p.bg_button_pressed)))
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
        return "Este equipo".into();
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string())
}

fn same_action(a: &MenuAction, b: &MenuAction) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn quick_action_meta(action: &MenuAction) -> Option<(&'static str, &'static str)> {
    match action {
        MenuAction::Cut => Some(("cut", "Cortar")),
        MenuAction::Copy => Some(("copy", "Copiar")),
        MenuAction::Rename => Some(("rename", "Cambiar nombre")),
        MenuAction::Share => Some(("share", "Compartir")),
        MenuAction::Delete => Some(("delete", "Eliminar")),
        _ => None,
    }
}

fn quick_button_width(label: &str) -> f32 {
    (label.chars().count() as f32 * 5.8 + 16.0).max(MENU_QUICK_W)
}

fn menu_has_top_row(menu: &Menu) -> bool {
    menu.items.iter().any(|item| is_quick_action(&item.action))
}

fn menu_size(menu: &Menu) -> (f32, f32) {
    let top = menu_has_top_row(menu);
    let mut width: f32 = if top {
        let mut w = 8.0;
        for action in [
            MenuAction::Cut,
            MenuAction::Copy,
            MenuAction::Rename,
            MenuAction::Share,
            MenuAction::Delete,
        ] {
            if let Some((_, label)) = quick_action_meta(&action) {
                w += quick_button_width(label);
            }
        }
        w
    } else {
        MENU_DEFAULT_W
    };
    let mut height = MENU_PAD * 2.0 + if top { MENU_TOP_ROW_H } else { 0.0 };
    let mut count = 0;
    for item in &menu.items {
        if top && is_quick_action(&item.action) {
            continue;
        }
        let label_w = item.label.chars().count() as f32 * 7.2;
        let shortcut_w = item
            .shortcut
            .map(|s| s.chars().count() as f32 * 6.2)
            .unwrap_or(0.0);
        let row_w = 8.0
            + 16.0
            + 10.0
            + label_w
            + if shortcut_w > 0.0 {
                24.0 + shortcut_w
            } else {
                0.0
            }
            + if item.checked { 18.0 } else { 0.0 }
            + if item.submenu.is_some() { 18.0 } else { 0.0 }
            + 12.0
            + 8.0;
        width = width.max(row_w);
        if item.separator_before && count > 0 {
            height += MENU_SEP_H;
        }
        height += MENU_ITEM_H;
        count += 1;
    }
    (width.clamp(MENU_MIN_W, MENU_MAX_W), height)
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
        .px(px(4.))
        .text_sm()
        .bg(rgb(p.bg_input))
        .border_1()
        .border_color(rgb(p.accent))
        .rounded(px(4.))
        .overflow_hidden()
        .children(text_with_cursor(
            &rename.text,
            rename.cursor,
            rename.selection,
            p,
        ))
}

fn detail_row_w(label: &'static str, value: String, label_w: f32, p: Palette) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .py(px(5.))
        .child(
            div()
                .w(px(label_w))
                .flex_none()
                .text_color(rgb(p.text_secondary))
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

fn detail_row(label: &'static str, value: String, p: Palette) -> Div {
    detail_row_w(label, value, 110.0, p)
}

#[derive(Clone, Copy)]
struct ColumnPlan {
    location: bool,
    modified: bool,
    kind: bool,
    size: bool,
}

fn column_plan(width: f32, searching: bool) -> ColumnPlan {
    let mut plan = ColumnPlan {
        location: searching,
        modified: true,
        kind: true,
        size: true,
    };
    let fixed = |plan: &ColumnPlan| -> f32 {
        (if plan.location { COL_LOCATION_W } else { 0.0 })
            + (if plan.modified { COL_MODIFIED_W } else { 0.0 })
            + (if plan.kind { COL_TYPE_W } else { 0.0 })
            + (if plan.size { COL_SIZE_W } else { 0.0 })
    };
    let min_name = 160.0;
    while fixed(&plan) + min_name > width {
        if plan.kind {
            plan.kind = false;
        } else if plan.modified {
            plan.modified = false;
        } else if plan.size {
            plan.size = false;
        } else if plan.location {
            plan.location = false;
        } else {
            break;
        }
    }
    plan
}

#[derive(Clone, Copy)]
enum DialogButtonKind {
    Primary,
    Secondary,
    Danger,
}

fn dialog_button(
    p: Palette,
    id: &'static str,
    label: impl Into<SharedString>,
    kind: DialogButtonKind,
    enabled: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(16.))
        .flex_none()
        .rounded(px(4.))
        .text_sm()
        .child(label.into());
    match kind {
        DialogButtonKind::Primary => {
            el = el.bg(rgb(p.accent_fill)).text_color(rgb(p.accent_text));
            if enabled {
                el = el
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.accent_fill_hover)))
                    .active(|s| s.bg(rgb(p.accent_fill_pressed)))
                    .on_mouse_down(MouseButton::Left, on_down);
            } else {
                el = el.opacity(0.5);
            }
        }
        DialogButtonKind::Secondary => {
            el = el
                .bg(rgb(p.bg_input))
                .border_1()
                .border_color(rgb(p.border_strong))
                .text_color(rgb(p.text));
            if enabled {
                el = el
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_button_hover)))
                    .active(|s| s.bg(rgb(p.bg_button_pressed)))
                    .on_mouse_down(MouseButton::Left, on_down);
            } else {
                el = el
                    .text_color(rgb(p.text_disabled))
                    .border_color(rgb(p.border_subtle));
            }
        }
        DialogButtonKind::Danger => {
            el = el.bg(rgb(p.close_hover)).text_color(rgb(0xFFFFFF));
            if enabled {
                el = el
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .active(|s| s.opacity(0.8))
                    .on_mouse_down(MouseButton::Left, on_down);
            }
        }
    }
    el
}

fn dialog_header(
    p: Palette,
    title: impl Into<SharedString>,
    close_id: &'static str,
    on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(48.))
        .px(px(16.))
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(
            div()
                .id(close_id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                .on_mouse_down(MouseButton::Left, on_close)
                .child(icon("dismiss", 16., p.icon_muted)),
        )
}

fn overlay(id: &'static str, p: Palette, child: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(p.scrim))
        .child(child)
}

fn dialog_shell(
    p: Palette,
    id: &'static str,
    width: f32,
    children: Vec<AnyElement>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .w(px(width))
        .rounded(px(8.))
        .bg(rgb(p.bg_menu))
        .border_1()
        .border_color(rgb(p.border_menu))
        .shadow(dialog_shadow(p))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(children)
}

impl FileManagerApp {
    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let maximized = window.is_maximized();
        let win_w = f32::from(window.viewport_size().width);
        let n = self.tabs.len().max(1) as f32;
        let avail = (win_w - CAPTION_W * 3.0 - 8.0 - 36.0 - n * 2.0).max(140.0);
        let tab_w = (avail / n).clamp(TAB_MIN_W, TAB_MAX_W);
        div()
            .flex()
            .items_center()
            .h(px(TITLEBAR_H))
            .flex_none()
            .bg(rgb(p.bg))
            .border_b_1()
            .border_color(rgb(p.bottom_border_line))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl(px(2.))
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
                            .w(px(32.))
                            .h(px(24.))
                            .ml(px(4.))
                            .flex_none()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .tooltip(tooltip("Nueva pestaña", p))
                            .hover(|s| s.bg(rgb(p.bg_tab_hover)))
                            .active(|s| s.bg(rgb(p.bg_tab_pressed)))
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
        let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_cell = cell.clone();
        let menu_cell = cell.clone();
        div()
            .id(("tab", ix))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(TAB_H))
            .w(px(width))
            .my(px(4.))
            .mr(px(2.))
            .flex_none()
            .pl(px(8.))
            .pr(px(2.))
            .rounded(px(6.))
            .when(active, |el| el.bg(rgb(p.bg_tab_active)))
            .when(!active, |el| {
                el.hover(|s| s.bg(rgb(p.bg_tab_hover)))
                    .active(|s| s.bg(rgb(p.bg_tab_pressed)))
            })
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
                icon("home", 16., place_icon_color("home", p)).into_any_element()
            } else {
                folder_icon(p).into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                    .text_color(rgb(if active { p.text } else { p.text_secondary }))
                    .child(title),
            )
            .child(
                div()
                    .id(("tab-close", ix))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(32.))
                    .h(px(24.))
                    .ml(px(4.))
                    .flex_none()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_tab_close_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(ix, window, cx);
                        }),
                    )
                    .child(
                        icon("dismiss", 16., p.icon_muted)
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
                "Minimizar",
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
                if maximized { "Restaurar" } else { "Maximizar" },
                false,
                cx.listener(|_, _, window, cx| {
                    cx.stop_propagation();
                    window.zoom_window();
                }),
            ))
            .child(self.caption_button(
                "win-close",
                "dismiss",
                "Cerrar",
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
        tip: &'static str,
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
            .tooltip(tooltip(tip, p))
            .on_mouse_down(MouseButton::Left, on_down);
        if close {
            el.hover(|s| s.bg(rgb(p.close_hover)))
                .active(|s| s.bg(rgb(0xB32A1C)))
                .child(
                    icon(icon_name, 12., p.icon)
                        .group_hover(group, |s| s.text_color(rgb(0xFFFFFF))),
                )
        } else {
            el.hover(|s| s.bg(rgb(p.bg_caption_hover)))
                .active(|s| s.bg(rgb(p.bg_caption_pressed)))
                .child(icon(icon_name, 12., p.icon))
        }
    }

    fn render_addressbar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let can_back = tab.history_pos > 0;
        let can_fwd = tab.history_pos + 1 < tab.history.len();
        let can_up = tab.path.parent().is_some();
        let editing = self.path_edit.is_some();
        let search_w = (f32::from(window.viewport_size().width) * 0.22).clamp(180.0, 320.0);
        let addr_cell = self.address_bounds.clone();
        let mut address = div()
            .id("address-bar")
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(CONTROL_H))
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(if editing { p.accent } else { p.border_input }))
            .cursor_text()
            .when(!editing, |el| {
                el.hover(|s| s.border_color(rgb(p.border_input_hover)))
            })
            .child(
                canvas(move |bounds, _, _| addr_cell.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.begin_path_edit(cx);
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
                    .overflow_hidden()
                    .text_sm()
                    .children(text_with_cursor(
                        &text,
                        self.path_edit_cursor(),
                        self.path_edit_selection(),
                        p,
                    )),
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
            .gap(px(8.))
            .h(px(ADDRESSBAR_H))
            .flex_none()
            .px(px(8.))
            .bg(rgb(p.bg_address_row))
            .child(nav_button(
                p,
                "nav-back",
                "arrow_left",
                "Atrás (Alt+Izquierda)",
                can_back,
                cx.listener(|this, _, _, cx| this.go_back(cx)),
            ))
            .child(nav_button(
                p,
                "nav-fwd",
                "arrow_right",
                "Adelante (Alt+Derecha)",
                can_fwd,
                cx.listener(|this, _, _, cx| this.go_forward(cx)),
            ))
            .child(nav_button(
                p,
                "nav-up",
                "arrow_up",
                "Subir (Alt+Arriba)",
                can_up,
                cx.listener(|this, _, _, cx| this.go_up(cx)),
            ))
            .child(nav_button(
                p,
                "nav-refresh",
                "arrow_clockwise",
                "Actualizar (F5)",
                true,
                cx.listener(|this, _, _, cx| this.reload_active(cx)),
            ))
            .child(address)
            .child(self.render_searchbox(search_w, cx))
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
            crumbs.push((None, "Este equipo".into(), PathBuf::from("/")));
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
        let mut out: Vec<AnyElement> = Vec::new();
        for (i, (icon_name, label, crumb_path)) in crumbs.into_iter().enumerate() {
            if i > 0 {
                out.push(icon("chevron_right", 12., p.text_secondary).into_any_element());
            }
            let target = crumb_path.clone();
            let mut crumb = div()
                .id(SharedString::from(format!(
                    "crumb-{i}-{}",
                    target.display()
                )))
                .flex()
                .items_center()
                .justify_center()
                .h(px(24.))
                .px(px(8.))
                .flex_none()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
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
                crumb = crumb.child(div().whitespace_nowrap().child(label));
            }
            out.push(crumb.into_any_element());
        }
        out
    }

    fn render_searchbox(&self, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let tab = self.tab();
        let active = self.search_active;
        let placeholder = format!("Buscar en {}", tab_title(&tab.path));
        let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_cell = cell.clone();
        let menu_cell = cell.clone();
        div()
            .id("search-box")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .w(px(width))
            .flex_none()
            .h(px(CONTROL_H))
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(if active { p.accent } else { p.border_input }))
            .cursor_text()
            .when(!active, |el| {
                el.hover(|s| s.border_color(rgb(p.border_input_hover)))
            })
            .child(bounds_probe(probe_cell))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.begin_search(cx);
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
            .when(tab.filter.is_empty(), |el| {
                el.when(active, |el| el.child(cursor_div(p))).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(p.text_tertiary))
                        .child(placeholder),
                )
            })
            .when(!tab.filter.is_empty(), |el| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(tab.filter.clone()),
                )
                .when(active, |el| el.child(cursor_div(p)))
            })
            .when(!tab.filter.is_empty(), |el| {
                el.child(
                    div()
                        .id("search-options")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(20.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_search_options_menu(anchor_from(&menu_cell, true), cx);
                            }),
                        )
                        .child(icon("chevron_down", 12., p.icon_muted)),
                )
                .child(
                    div()
                        .id("search-clear")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(20.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.clear_search(cx);
                            }),
                        )
                        .child(icon("dismiss", 12., p.icon_muted)),
                )
            })
            .child(icon("search", 16., p.icon_muted))
    }

    fn render_commandbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let has_sel = !tab.selected.is_empty();
        let single_sel = tab.selected.len() == 1;
        let has_clip = self.clipboard.is_some();
        let zip_selected: Option<PathBuf> = if single_sel {
            tab.selected.iter().next().and_then(|path| {
                tab.entries
                    .iter()
                    .find(|entry| &entry.path == path)
                    .and_then(|entry| {
                        if !entry.is_dir() && entry.ext == "zip" {
                            Some(entry.path.clone())
                        } else {
                            None
                        }
                    })
            })
        } else {
            None
        };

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
            .border_b_1()
            .border_color(rgb(p.border_strong))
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
                "Cortar (Ctrl+X)",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.copy_selection(true, cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-copy",
                "copy",
                "Copiar (Ctrl+C)",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.copy_selection(false, cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-paste",
                "clipboard_paste",
                "Pegar (Ctrl+V)",
                has_clip,
                None,
                cx.listener(|this, _, _, cx| this.paste(cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-rename",
                "rename",
                "Cambiar nombre (F2)",
                single_sel,
                None,
                cx.listener(|this, _, _, cx| this.begin_rename(cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-share",
                "share",
                "Compartir",
                has_sel,
                None,
                cx.listener(|this, _, _, cx| this.share_selection(cx)),
            ))
            .child(cmd_icon_button(
                p,
                "cmd-delete",
                "delete",
                "Eliminar (Supr)",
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
                "Más opciones",
                true,
                Some(more_bounds),
                cx.listener(move |this, _, _, cx| {
                    let anchor = anchor_from(&more_cell, true);
                    this.open_more_menu(anchor, cx);
                }),
            ))
            .when_some(zip_selected, |el, zip| {
                el.child(vsep(p)).child(cmd_labeled_button(
                    p,
                    "cmd-extract",
                    CmdLabel {
                        label: "Extraer todo",
                        icon: "archive",
                        chevron: false,
                    },
                    true,
                    None,
                    cx.listener(move |this, _, _, cx| {
                        this.extract_selection(zip.clone(), false, cx)
                    }),
                ))
            })
            .child(vsep(p))
            .child(div().flex_1())
            .child(
                cmd_labeled_button(
                    p,
                    "cmd-details",
                    CmdLabel {
                        label: "Detalles",
                        icon: "panel_right",
                        chevron: false,
                    },
                    true,
                    None,
                    cx.listener(|this, _, _, cx| this.toggle_details_pane(cx)),
                )
                .when(self.details_pane, |el| el.bg(rgb(p.bg_button_hover))),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let current = self.tab().path.clone();
        let mut order: Vec<(usize, bool)> = Vec::new();
        for (ix, place) in self.places.iter().enumerate() {
            if matches!(
                place.kind,
                PlaceKind::Home | PlaceKind::UserDir | PlaceKind::Pinned | PlaceKind::Favorite
            ) {
                order.push((ix, false));
            }
        }
        let mut sep = true;
        for (ix, place) in self.places.iter().enumerate() {
            if matches!(place.kind, PlaceKind::Root | PlaceKind::Mount) {
                order.push((ix, sep));
                sep = false;
            }
        }
        let mut sep = true;
        for (ix, place) in self.places.iter().enumerate() {
            if place.kind == PlaceKind::Trash {
                order.push((ix, sep));
                sep = false;
            }
        }
        div()
            .id("sidebar")
            .flex()
            .flex_col()
            .w(px(SIDEBAR_W))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_sidebar))
            .border_r_1()
            .border_color(rgb(p.border_subtle))
            .py(px(4.))
            .overflow_y_scroll()
            .children(order.into_iter().flat_map(|(ix, sep)| {
                let place = &self.places[ix];
                let active = current == place.path;
                let path = place.path.clone();
                let is_mount = place.kind == PlaceKind::Mount;
                let can_eject = place.can_eject;
                let can_unmount = place.can_unmount;
                let free_tip = place.free_space.map(|free| match place.total_space {
                    Some(total) => format!(
                        "{} libres de {}",
                        format_size_es(free),
                        format_size_es(total)
                    ),
                    None => format!("{} libres", format_size_es(free)),
                });
                let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
                let probe_cell = cell.clone();
                let menu_cell = cell.clone();
                let mut items: Vec<AnyElement> = Vec::new();
                if sep {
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
                let mut row = div()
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
                    .when(active, |el| {
                        el.bg(rgb(p.bg_sidebar_selected))
                            .hover(|s| s.bg(rgb(p.bg_sidebar_selected_hover)))
                    })
                    .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_sidebar_hover))))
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
                    .when_some(free_tip, |el, tip| el.tooltip(tooltip_dyn(tip, p)))
                    .child(icon(place.icon, 16., icon_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(place_label(&place.label)),
                    );
                if is_mount && (can_eject || can_unmount) {
                    let eject_path = place.path.clone();
                    row = row.child(
                        div()
                            .id(("place-eject", ix))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .tooltip(tooltip(if can_eject { "Expulsar" } else { "Desmontar" }, p))
                            .hover(|s| s.bg(rgb(p.bg_sidebar_selected_hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.unmount_place(eject_path.clone(), can_eject, cx);
                                }),
                            )
                            .child(icon("eject", 14., p.icon_muted)),
                    );
                }
                items.push(row.into_any_element());
                items
            }))
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        crate::PROBE_CONTENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = self.palette;
        let view_mode = self.tab().view_mode;
        let chrome = TITLEBAR_H
            + ADDRESSBAR_H
            + COMMANDBAR_H
            + STATUSBAR_H
            + if view_mode == ViewMode::Details {
                LIST_HEADER_H
            } else {
                0.0
            };
        let viewport_h = (f32::from(window.viewport_size().height) - chrome).max(32.0);
        let focused = window.is_window_active();
        let (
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
            width,
        ) = {
            let tab = self.tab();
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
                let panes = if self.details_pane {
                    DETAILS_PANE_W
                } else {
                    0.0
                } + if self.preview_pane {
                    PREVIEW_PANE_W
                } else {
                    0.0
                };
                (f32::from(window.viewport_size().width) - SIDEBAR_W - panes).max(120.0)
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
                len, loading, error, empty, empty_text, offset, scroll, columns, cell_h, cell_w,
                list_top, width,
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
                            probe_row_view(cx, 2, ix, focused, 0.0, cell_w, cell_h)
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
                .map(|ix| probe_row_view(cx, 0, ix, focused, 0.0, 0.0, 0.0).into_any_element())
                .collect()
        } else {
            (first_row..end_row)
                .map(|ix| probe_row_view(cx, 1, ix, focused, width, 0.0, 0.0).into_any_element())
                .collect()
        };
        let show_scrollbar = content_h > viewport_h + 1.0;
        let thumb_h = if content_h > 0.0 {
            (viewport_h * viewport_h / content_h)
                .max(30.0)
                .min(viewport_h)
        } else {
            0.0
        };
        let thumb_top = if max_offset > 0.0 {
            (offset / max_offset) * (viewport_h - thumb_h)
        } else {
            0.0
        };
        let list_top = if list_top > 0.0 { list_top } else { LIST_TOP };
        let header = if view_mode == ViewMode::Details {
            Some(self.render_list_header(width, cx))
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
                            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                                if event.modifiers.control {
                                    let delta = match event.delta {
                                        ScrollDelta::Pixels(p) => f32::from(p.y),
                                        ScrollDelta::Lines(p) => p.y,
                                        ScrollDelta::Pages(p) => p.y,
                                    };
                                    if delta != 0.0 {
                                        this.cycle_view_mode(if delta > 0.0 { -1 } else { 1 }, cx);
                                    }
                                }
                                cx.notify();
                            }))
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
                                .text_sm()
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
                                .text_sm()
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
                                .text_sm()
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
                .h(px(LIST_HEADER_H))
                .px(px(12.))
                .flex_none()
                .border_b_1()
                .border_color(rgb(p.separator))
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
                format_size_es(entry.size)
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
                    .gap(px(6.))
                    .p(px(12.))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .py(px(8.))
                            .child(file_icon_sized(entry, p, 48.)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(detail_row_w("Tipo", kind, 84.0, p))
                    .child(detail_row_w("Ubicación", location, 84.0, p))
                    .child(detail_row_w("Tamaño", size, 84.0, p))
                    .child(detail_row_w("Modificado", modified, 84.0, p))
                    .into_any_element(),
            );
            children.push(
                div()
                    .px(px(12.))
                    .pb(px(12.))
                    .child(
                        div()
                            .id("details-props")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(32.))
                            .rounded(px(4.))
                            .bg(rgb(p.bg_input))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .text_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.bg_button_hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_properties(path.clone(), cx);
                                }),
                            )
                            .child("Propiedades"),
                    )
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .p(px(12.))
                    .text_color(rgb(p.text_secondary))
                    .child("Selecciona un elemento para ver sus detalles.")
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .w(px(DETAILS_PANE_W))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_content))
            .border_l_1()
            .border_color(rgb(p.separator))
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
                .h(px(LIST_HEADER_H))
                .px(px(12.))
                .flex_none()
                .border_b_1()
                .border_color(rgb(p.separator))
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
                format_size_es(entry.size)
            };
            children.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .p(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w_full()
                            .h(px(160.))
                            .rounded(px(4.))
                            .bg(rgb(p.bg_row_hover))
                            .child(file_icon_sized(entry, p, 64.)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(detail_row_w("Tipo", kind, 84.0, p))
                    .child(detail_row_w("Tamaño", size, 84.0, p))
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .p(px(12.))
                    .text_color(rgb(p.text_secondary))
                    .child("Selecciona un elemento para ver la vista previa.")
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .w(px(PREVIEW_PANE_W))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_content))
            .border_l_1()
            .border_color(rgb(p.separator))
            .children(children)
    }

    fn render_list_header(&self, list_w: f32, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let searching = self.tab().searching;
        let plan = column_plan(list_w, searching);
        let mut el = div()
            .flex()
            .items_center()
            .h(px(LIST_HEADER_H))
            .flex_none()
            .bg(rgb(p.bg_content))
            .text_color(rgb(p.text_secondary))
            .child(self.header_cell("Nombre", SortKey::Name, None, false, cx));
        if plan.location {
            el = el.child(self.header_cell(
                "Ubicación",
                SortKey::Name,
                Some(COL_LOCATION_W),
                false,
                cx,
            ));
        }
        if plan.modified {
            el = el.child(self.header_cell(
                "Fecha de modificación",
                SortKey::Modified,
                Some(COL_MODIFIED_W),
                false,
                cx,
            ));
        }
        if plan.kind {
            el = el.child(self.header_cell("Tipo", SortKey::Type, Some(COL_TYPE_W), false, cx));
        }
        if plan.size {
            el = el.child(self.header_cell("Tamaño", SortKey::Size, Some(COL_SIZE_W), true, cx));
        }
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
            el = el.w(px(width)).px(px(6.));
        } else {
            el = el.flex_1().min_w_0();
        }
        if right {
            el = el.justify_end();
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
                    .top(px(6.))
                    .w(px(1.))
                    .h(px(16.))
                    .bg(rgb(p.border_subtle)),
            );
        }
        el
    }

    fn render_icon_cell(
        &self,
        visible_ix: usize,
        cell_w: f32,
        cell_h: f32,
        focused: bool,
        cx: &RowCx,
    ) -> Stateful<Div> {
        crate::PROBE_ROWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
        let sel_bg = if focused {
            p.bg_selected
        } else {
            p.bg_selected_inactive
        };
        div()
            .id(("icon-cell", visible_ix))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .w(px(cell_w))
            .h(px(cell_h))
            .flex_none()
            .px(px(4.))
            .rounded(px(4.))
            .when(selected, |el| {
                el.bg(rgb(sel_bg)).border_1().border_color(rgb(if focused {
                    p.border_selected
                } else {
                    p.border_subtle
                }))
            })
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_row_hover))))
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
                el.child(
                    div()
                        .w_full()
                        .text_center()
                        .truncate()
                        .text_sm()
                        .child(name),
                )
            })
    }

    fn render_list_row(&self, visible_ix: usize, focused: bool, cx: &RowCx) -> Stateful<Div> {
        crate::PROBE_ROWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
            format_size_es(entry.size)
        };
        let location = if self.tab().searching {
            entry.location.clone()
        } else {
            String::new()
        };
        let icon_element = file_icon_element(entry, p);
        let sel_bg = if focused {
            p.bg_selected
        } else {
            p.bg_selected_inactive
        };
        div()
            .id(("list-row", visible_ix))
            .relative()
            .flex()
            .items_center()
            .h(px(self.tab().view_mode.row_height()))
            .w_full()
            .flex_none()
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_row_hover))))
            .when(cut, |el| el.opacity(0.5))
            .when(selected, |el| {
                el.child(
                    div()
                        .id(("list-row-selection", visible_ix))
                        .absolute()
                        .left(px(4.))
                        .right(px(4.))
                        .top(px(1.))
                        .bottom(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(sel_bg))
                        .border_1()
                        .border_color(rgb(if focused {
                            p.border_selected
                        } else {
                            p.border_subtle
                        })),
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
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .pl(px(8.))
                    .pr(px(8.))
                    .child(icon_element)
                    .when(renaming, |el| {
                        el.child(rename_box(self.rename.as_ref().unwrap(), p))
                    })
                    .when(!renaming, |el| {
                        el.child(div().flex_1().min_w_0().truncate().text_sm().child(name))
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
                    .w(px(COL_SIZE_W))
                    .flex_none()
                    .pr(px(8.))
                    .text_right()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(size),
            )
    }

    fn render_row(
        &self,
        visible_ix: usize,
        focused: bool,
        list_w: f32,
        cx: &RowCx,
    ) -> Stateful<Div> {
        crate::PROBE_ROWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = self.palette;
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return div().id(("row", visible_ix));
        };
        let entry = &self.tab().entries[entry_ix];
        let selected = self.tab().selected.contains(&entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let cut = self.is_cut(&entry.path);
        let searching = self.tab().searching;
        let plan = column_plan(list_w, searching);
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
            format_size_es(entry.size)
        };
        let location = if searching {
            entry.location.clone()
        } else {
            String::new()
        };
        let icon_element = file_icon_element(entry, p);
        let sel_bg = if focused {
            p.bg_selected
        } else {
            p.bg_selected_inactive
        };
        div()
            .id(("row", visible_ix))
            .relative()
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex_none()
            .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_row_hover))))
            .when(cut, |el| el.opacity(0.5))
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
                        .bg(rgb(sel_bg))
                        .border_1()
                        .border_color(rgb(if focused {
                            p.border_selected
                        } else {
                            p.border_subtle
                        })),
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
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .pl(px(8.))
                    .pr(px(8.))
                    .child(icon_element)
                    .when(renaming, |el| {
                        el.child(rename_box(self.rename.as_ref().unwrap(), p))
                    })
                    .when(!renaming, |el| {
                        el.child(div().flex_1().min_w_0().truncate().text_sm().child(name))
                    }),
            )
            .when(plan.location, |el| {
                el.child(
                    div()
                        .w(px(COL_LOCATION_W))
                        .flex_none()
                        .px(px(6.))
                        .truncate()
                        .text_color(rgb(p.text_secondary))
                        .child(location),
                )
            })
            .when(plan.modified, |el| {
                el.child(
                    div()
                        .w(px(COL_MODIFIED_W))
                        .flex_none()
                        .px(px(6.))
                        .truncate()
                        .text_color(rgb(p.text_secondary))
                        .child(modified),
                )
            })
            .when(plan.kind, |el| {
                el.child(
                    div()
                        .w(px(COL_TYPE_W))
                        .flex_none()
                        .px(px(6.))
                        .truncate()
                        .text_color(rgb(p.text_secondary))
                        .child(type_label),
                )
            })
            .when(plan.size, |el| {
                el.child(
                    div()
                        .w(px(COL_SIZE_W))
                        .flex_none()
                        .px(px(6.))
                        .text_right()
                        .text_color(rgb(p.text_secondary))
                        .child(size),
                )
            })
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
        let view_button =
            |mode: ViewMode, icon_name: &'static str, tip: &'static str, id: &'static str| {
                let active = view_mode == mode;
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .flex_none()
                    .rounded(px(4.))
                    .tooltip(tooltip(tip, p))
                    .when(active, |el| el.bg(rgb(p.bg_button_hover)))
                    .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_button_hover))))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.set_view_mode(mode, cx)),
                    )
                    .child(icon(
                        icon_name,
                        16.,
                        if active { p.icon } else { p.icon_muted },
                    ))
            };
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(STATUSBAR_H))
            .flex_none()
            .px(px(12.))
            .bg(rgb(p.bg_statusbar))
            .border_t_1()
            .border_color(rgb(p.separator))
            .text_color(rgb(p.text_secondary))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().truncate().child(summary.text))
                    .when_some(progress, |el, (label, ratio)| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .flex_none()
                                .child(div().max_w(px(160.)).truncate().child(label))
                                .child(
                                    div()
                                        .w(px(80.))
                                        .h(px(4.))
                                        .rounded(px(2.))
                                        .bg(rgb(p.border_strong))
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
                    .child(view_button(
                        ViewMode::Details,
                        "view_list",
                        "Detalles",
                        "view-details",
                    ))
                    .child(view_button(
                        ViewMode::LargeIcons,
                        "grid",
                        "Iconos grandes",
                        "view-grid",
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
                .map(format_size_es)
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
                        .map(format_size_es)
                        .unwrap_or_else(|| "—".to_string());
                    let total = props
                        .total_space
                        .map(format_size_es)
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
                if !props.path.as_os_str().is_empty() {
                    content.push(
                        row("Ruta completa", props.path.display().to_string()).into_any_element(),
                    );
                }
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
                    .py(px(4.))
                    .text_color(rgb(p.danger))
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        let tab_button = |tab: PropertiesTab, id: &'static str| {
            let active = props.tab == tab;
            div()
                .id(id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .h(px(32.))
                .px(px(12.))
                .rounded(px(4.))
                .text_sm()
                .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                .when(!active, |el| {
                    el.text_color(rgb(p.text_secondary))
                        .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_properties_tab(tab, cx);
                    }),
                )
                .child(tab.label())
                .when(active, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left(px(10.))
                            .right(px(10.))
                            .bottom(px(0.))
                            .h(px(2.))
                            .rounded(px(1.))
                            .bg(rgb(p.accent)),
                    )
                })
        };
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            dialog_header(
                p,
                "Propiedades",
                "props-close",
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.properties = None;
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .pb(px(4.))
                .child(if props.is_dir {
                    folder_icon(p).into_any_element()
                } else {
                    icon("document", 16., p.icon_muted).into_any_element()
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(props.name.clone()),
                )
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(12.))
                .pt(px(4.))
                .child(tab_button(PropertiesTab::General, "props-tab-general"))
                .child(tab_button(PropertiesTab::Details, "props-tab-details"))
                .into_any_element(),
        );
        children.push(
            div()
                .id("props-content")
                .flex()
                .flex_col()
                .px(px(16.))
                .py(px(4.))
                .max_h(px(320.))
                .overflow_y_scroll()
                .children(content)
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .px(px(16.))
                .py(px(12.))
                .child(dialog_button(
                    p,
                    "props-ok",
                    "Aceptar",
                    DialogButtonKind::Primary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.properties = None;
                        cx.notify();
                    }),
                ))
                .child(dialog_button(
                    p,
                    "props-cancel",
                    "Cancelar",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.properties = None;
                        cx.notify();
                    }),
                ))
                .child(dialog_button(
                    p,
                    "props-apply",
                    "Aplicar",
                    DialogButtonKind::Secondary,
                    false,
                    |_, _, _| {},
                ))
                .into_any_element(),
        );
        overlay(
            "props-overlay",
            p,
            dialog_shell(p, "props-dialog", 460.0, children),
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
        children.push(
            dialog_header(
                p,
                "Abrir con",
                "openwith-close",
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_with = None;
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(
            div()
                .px(px(16.))
                .pb(px(4.))
                .text_sm()
                .text_color(rgb(p.text_secondary))
                .truncate()
                .child(file_name)
                .into_any_element(),
        );
        let mut list: Vec<AnyElement> = Vec::new();
        if state.loading {
            list.push(
                div()
                    .py(px(16.))
                    .px(px(16.))
                    .text_color(rgb(p.text_secondary))
                    .child("Buscando aplicaciones…")
                    .into_any_element(),
            );
        } else if let Some(error) = state.error.as_ref() {
            list.push(
                div()
                    .py(px(16.))
                    .px(px(16.))
                    .text_color(rgb(p.danger))
                    .child(error.clone())
                    .into_any_element(),
            );
        } else {
            for (ix, app) in state.apps.iter().enumerate() {
                let app_id = app.id.clone();
                let name = app.name.clone();
                let is_default = app.is_default;
                list.push(
                    div()
                        .id(("openwith-app", ix))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(36.))
                        .px(px(8.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.choose_open_with(&app_id, cx);
                            }),
                        )
                        .child(icon("app_generic", 16., p.icon))
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(name))
                        .when(is_default, |el| {
                            el.child(
                                div()
                                    .flex_none()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(rgb(p.bg_button_hover))
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .child("Predeterminada"),
                            )
                        })
                        .into_any_element(),
                );
            }
        }
        children.push(
            div()
                .id("openwith-list")
                .flex()
                .flex_col()
                .px(px(8.))
                .py(px(4.))
                .max_h(px(280.))
                .overflow_y_scroll()
                .children(list)
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .justify_end()
                .px(px(16.))
                .py(px(12.))
                .child(dialog_button(
                    p,
                    "openwith-cancel",
                    "Cancelar",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_with = None;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        );
        overlay(
            "openwith-overlay",
            p,
            dialog_shell(p, "openwith-dialog", 440.0, children),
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
        let apply_all = dialog.apply_all;
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(48.))
                .px(px(16.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Conflicto al pegar"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(format!("Conflicto {index} de {count}")),
                )
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(16.))
                .pb(px(12.))
                .child(div().text_sm().child(format!(
                    "Ya existe {kind} «{name}» en la carpeta de destino."
                )))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(target),
                )
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .pb(px(8.))
                .child(dialog_button(
                    p,
                    "conflict-replace",
                    "Reemplazar",
                    DialogButtonKind::Primary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.resolve_conflict(ConflictPolicy::Replace, cx);
                    }),
                ))
                .child(dialog_button(
                    p,
                    "conflict-skip",
                    "Omitir",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.resolve_conflict(ConflictPolicy::Skip, cx);
                    }),
                ))
                .child(dialog_button(
                    p,
                    "conflict-keep-both",
                    "Conservar ambos",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.resolve_conflict(ConflictPolicy::KeepBoth, cx);
                    }),
                ))
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.))
                .pb(px(12.))
                .child(
                    div()
                        .id("conflict-apply-all")
                        .flex()
                        .items_center()
                        .gap(px(8.))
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
                                .flex_none()
                                .rounded(px(3.))
                                .border_1()
                                .border_color(rgb(p.border_strong))
                                .when(apply_all, |el| {
                                    el.bg(rgb(p.accent)).border_color(rgb(p.accent)).child(icon(
                                        "checkmark",
                                        12.,
                                        p.accent_text,
                                    ))
                                }),
                        )
                        .child(div().text_sm().child("Aplicar a todos")),
                )
                .child(dialog_button(
                    p,
                    "conflict-cancel",
                    "Cancelar",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.cancel_conflict(cx);
                    }),
                ))
                .into_any_element(),
        );
        overlay(
            "conflict-overlay",
            p,
            dialog_shell(p, "conflict-dialog", 460.0, children),
        )
    }

    fn render_confirm(&self, dialog: &ConfirmDialog, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            div()
                .flex()
                .items_center()
                .h(px(48.))
                .px(px(16.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(dialog.title.clone()),
                )
                .into_any_element(),
        );
        children.push(
            div()
                .px(px(16.))
                .pb(px(12.))
                .text_sm()
                .child(dialog.message.clone())
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .px(px(16.))
                .py(px(12.))
                .child(dialog_button(
                    p,
                    "confirm-cancel",
                    "Cancelar",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.cancel_confirm(cx);
                    }),
                ))
                .child(dialog_button(
                    p,
                    "confirm-ok",
                    dialog.confirm_label.clone(),
                    DialogButtonKind::Danger,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.confirm_action(cx);
                    }),
                ))
                .into_any_element(),
        );
        overlay(
            "confirm-overlay",
            p,
            dialog_shell(p, "confirm-dialog", 440.0, children),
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
        let pos = menu.resolved_position(window.viewport_size(), size(px(width), px(height)));
        let menu_x = f32::from(pos.x);
        let menu_y = f32::from(pos.y);
        let mut children: Vec<AnyElement> = Vec::new();
        let mut item_top = menu_y + MENU_PAD + if top { MENU_TOP_ROW_H } else { 0.0 };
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
                    .w(px(quick_button_width(label)))
                    .h(px(56.))
                    .flex_none()
                    .rounded(px(4.))
                    .text_color(rgb(if enabled { p.text } else { p.text_disabled }))
                    .child(icon(
                        icon_name,
                        20.,
                        if enabled { p.icon } else { p.text_disabled },
                    ))
                    .child(div().whitespace_nowrap().child(label));
                if enabled && let Some(act) = act {
                    btn = btn
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                        .active(|s| s.bg(rgb(p.bg_menu_pressed)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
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
                    .bg(rgb(p.border_menu))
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
                        .bg(rgb(p.border_menu))
                        .into_any_element(),
                );
                item_top += MENU_SEP_H;
            }
            count += 1;
            let action = item.action.clone();
            let enabled = item.enabled;
            let highlighted = menu.highlight == Some(ix) && enabled;
            let submenu = item.submenu.clone();
            let has_submenu = submenu.is_some();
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
                .when(highlighted, |el| el.bg(rgb(p.bg_menu_hover)))
                .text_color(rgb(if enabled { p.text } else { p.text_disabled }));
            if enabled {
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                    .active(|s| s.bg(rgb(p.bg_menu_pressed)));
                if let Some(submenu_items) = submenu {
                    let anchor = MenuAnchor {
                        left: px(menu_x),
                        right: px(menu_x + width),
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
                                highlight: None,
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
                    .text_sm()
                    .child(item.label.clone()),
            );
            if item.checked {
                row = row.child(icon("checkmark", 14., p.accent));
            }
            if let Some(shortcut) = item.shortcut {
                row = row.child(
                    div()
                        .flex_none()
                        .text_color(rgb(p.text_secondary))
                        .child(shortcut),
                );
            }
            if has_submenu {
                row = row.child(icon("chevron_right", 12., p.text_secondary));
            }
            children.push(row.into_any_element());
            item_top += MENU_ITEM_H;
        }
        div()
            .id("context-menu")
            .absolute()
            .left(pos.x)
            .top(pos.y)
            .w(px(width))
            .flex()
            .flex_col()
            .py(px(MENU_PAD))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border_menu))
            .rounded(px(8.))
            .shadow(menu_shadow(p))
            .children(children)
    }
}

thread_local! {
    static PROBE_CONTENT_VIEW: std::cell::RefCell<Option<gpui::Entity<ProbeContentPane>>> =
        const { std::cell::RefCell::new(None) };
}

struct ProbeContentPane {
    app: gpui::Entity<FileManagerApp>,
}

impl Render for ProbeContentPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        app.update(cx, |app, cx| app.render_content(window, cx))
    }
}

struct RowCx {
    app: WeakEntity<FileManagerApp>,
}

impl RowCx {
    fn listener<E: ?Sized>(
        &self,
        listener: impl Fn(&mut FileManagerApp, &E, &mut Window, &mut Context<FileManagerApp>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let app = self.app.clone();
        move |event: &E, window: &mut Window, cx: &mut App| {
            app.update(cx, |app, cx| listener(app, event, window, cx))
                .ok();
        }
    }
}

struct ProbeRowView {
    app: Entity<FileManagerApp>,
    kind: u8,
    visible_ix: usize,
    focused: bool,
    list_w: f32,
    cell_w: f32,
    cell_h: f32,
}

impl Render for ProbeRowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        let row_cx = RowCx {
            app: self.app.downgrade(),
        };
        let (kind, ix, focused, list_w, cell_w, cell_h) = (
            self.kind,
            self.visible_ix,
            self.focused,
            self.list_w,
            self.cell_w,
            self.cell_h,
        );
        app.read_with(cx, |app, _| match kind {
            0 => app.render_list_row(ix, focused, &row_cx).into_any_element(),
            1 => app
                .render_row(ix, focused, list_w, &row_cx)
                .into_any_element(),
            _ => app
                .render_icon_cell(ix, cell_w, cell_h, focused, &row_cx)
                .into_any_element(),
        })
    }
}

type ProbeRowMeta = (u8, bool, f32, f32, f32);
type ProbeRowMap = std::collections::HashMap<usize, Entity<ProbeRowView>>;
type ProbeRowMetaMap = std::collections::HashMap<usize, ProbeRowMeta>;

thread_local! {
    static PROBE_ROW_VIEWS: std::cell::RefCell<ProbeRowMap> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static PROBE_ROW_META: std::cell::RefCell<ProbeRowMetaMap> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn probe_row_view(
    cx: &mut Context<FileManagerApp>,
    kind: u8,
    visible_ix: usize,
    focused: bool,
    list_w: f32,
    cell_w: f32,
    cell_h: f32,
) -> Entity<ProbeRowView> {
    let meta = (kind, focused, list_w, cell_w, cell_h);
    let existing = PROBE_ROW_VIEWS.with(|m| m.borrow().get(&visible_ix).cloned());
    if let Some(view) = existing {
        let changed = PROBE_ROW_META.with(|m| m.borrow().get(&visible_ix) != Some(&meta));
        if changed {
            PROBE_ROW_META.with(|m| m.borrow_mut().insert(visible_ix, meta));
            view.update(cx, |v, cx| {
                v.kind = kind;
                v.focused = focused;
                v.list_w = list_w;
                v.cell_w = cell_w;
                v.cell_h = cell_h;
                cx.notify();
            });
        }
        return view;
    }
    let parent = cx.entity();
    let view = cx.new(|_| ProbeRowView {
        app: parent,
        kind,
        visible_ix,
        focused,
        list_w,
        cell_w,
        cell_h,
    });
    PROBE_ROW_VIEWS.with(|m| m.borrow_mut().insert(visible_ix, view.clone()));
    PROBE_ROW_META.with(|m| m.borrow_mut().insert(visible_ix, meta));
    view
}

impl Render for FileManagerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::PROBE_RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let content_view = PROBE_CONTENT_VIEW.with(|cell| {
            let mut cell = cell.borrow_mut();
            if cell.is_none() {
                let parent = cx.entity();
                *cell = Some(cx.new(|_| ProbeContentPane { app: parent }));
            }
            cell.clone().unwrap()
        });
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
            .child(self.render_addressbar(window, cx))
            .child(self.render_commandbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(content_view),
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
