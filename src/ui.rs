use crate::app::{
    BulkRenameDialog, COL_NAME_MIN, ColumnId, ConfirmDialog, ConflictDialog, DragPreviewInfo,
    DropTarget, FileDrag, FileManagerApp, ICON_CELL_GAP_X, ICON_CELL_GAP_Y, ICON_SIZE_MAX,
    ICON_SIZE_MIN, MarqueeState, Menu, MenuAction, MenuAnchor, OpenWithState, PatternDialog,
    PropertiesState, RenameState, TAB_GAP, TAB_PANEL_ROW_H, TAB_PANEL_W, Tab, TabDrag, ThemeChoice,
    ThumbState, ViewMode, clamp_column_width, drop_target_allows, is_quick_action, tab_drop_target,
    tab_panel_list_height, tab_panel_max_scroll, tab_strip_layout, tab_title,
};
use crate::dbus::PickerKind;
use crate::file_kind;
use crate::fs::{self, Entry, SortKey};
use crate::ops::{self, ConflictPolicy};
use crate::places::{self, Place, PlaceKind};
use crate::props;
use crate::search::SearchScope;
use crate::theme::{Palette, ThemeMode};
use crate::thumbs;
use gpui::prelude::*;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const TITLEBAR_H: f32 = 40.0;
const ADDRESSBAR_H: f32 = 48.0;
const LIST_HEADER_H: f32 = 28.0;
const STATUSBAR_H: f32 = 28.0;
const CHROME_H: f32 = TITLEBAR_H + ADDRESSBAR_H + STATUSBAR_H;
const SIDEBAR_MIN_W: f32 = 160.0;
const SIDEBAR_MAX_W: f32 = 360.0;
const SIDEBAR_RAIL_W: f32 = 48.0;
const SETTINGS_W: f32 = 480.0;
const SLIDER_W: f32 = 180.0;
const SCROLLBAR_GUTTER: f32 = 14.0;
const DETAILS_PANE_W: f32 = 280.0;
const PREVIEW_PANE_W: f32 = 320.0;
const COL_SIZE_W: f32 = 80.0;
const HSCROLLBAR_H: f32 = 14.0;
const TAB_H: f32 = 30.0;
const TAB_SEARCH_W: f32 = 32.0;
const TAB_SEARCH_MARGIN: f32 = 6.0;
const CONTROL_H: f32 = 28.0;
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

fn tooltip(
    text: impl Into<SharedString>,
    p: Palette,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |_, cx| {
        cx.new(|_| TooltipView {
            text: text.clone(),
            palette: p,
        })
        .into()
    }
}

fn keyed_view<S: 'static>(
    window: &mut Window,
    cx: &mut App,
    key: &'static str,
    init: impl FnOnce() -> S,
) -> Entity<S> {
    window.with_global_id(ElementId::Name(key.into()), |global_id, window| {
        window.with_element_state(global_id, |state: Option<Entity<S>>, _| match state {
            Some(state) => (state.clone(), state),
            None => {
                let state = cx.new(|_| init());
                (state.clone(), state)
            }
        })
    })
}

struct DragPreviewView {
    info: Option<DragPreviewInfo>,
    offset: Point<Pixels>,
    palette: Palette,
}

impl Render for DragPreviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let mods = window.modifiers();
        let copy = mods.control && !mods.shift;
        let Some(info) = self.info.as_ref() else {
            return div().into_any_element();
        };
        let count = info.count.max(1);
        let app: &App = cx;
        let icon_el: AnyElement = if info.is_dir {
            folder_icon_sized(p, 18., app)
        } else if let Some(image) = file_icon_image(info.icon, 18., app) {
            img(image)
                .w(px(18.))
                .h(px(18.))
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            icon("document", 18., p.icon_muted).into_any_element()
        };
        let mut pill = div()
            .absolute()
            .left(px(f32::from(self.offset.x) + 14.0))
            .top(px(f32::from(self.offset.y) + 18.0))
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(34.))
            .px(px(12.))
            .rounded(px(17.))
            .bg(rgba((p.bg_menu << 8) | 0xF0))
            .border_1()
            .border_color(rgb(p.border_menu))
            .shadow(menu_shadow(p))
            .text_color(rgb(p.text))
            .child(icon_el);
        if let Some(name) = info.name.as_ref() {
            pill = pill.child(
                div()
                    .max_w(px(190.))
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.clone()),
            );
        }
        pill = pill.child(
            div()
                .whitespace_nowrap()
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child(if count == 1 {
                    "1 elemento".to_string()
                } else {
                    format!("{count} elementos")
                }),
        );
        if copy {
            pill = pill.child(
                div()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(rgb(p.accent))
                    .text_color(rgb(p.accent_text))
                    .text_xs()
                    .child("Copiar"),
            );
        }
        let cursor_canvas = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let mods = window.modifiers();
                if mods.control && !mods.shift {
                    window.set_window_cursor_style(CursorStyle::DragCopy);
                } else {
                    window.set_window_cursor_style(CursorStyle::Arrow);
                }
            },
        )
        .size(px(0.));
        div()
            .relative()
            .child(pill)
            .child(cursor_canvas)
            .into_any_element()
    }
}

struct TabDragPreviewView {
    title: SharedString,
    palette: Palette,
}

impl Render for TabDragPreviewView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.accent))
            .shadow(menu_shadow(p))
            .text_xs()
            .text_color(rgb(p.text))
            .child(self.title.clone())
    }
}

fn x11_window_id(window: &Window) -> Option<u32> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        raw_window_handle::RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        _ => None,
    }
}

fn attach_drag_source(el: Stateful<Div>, entry: &Entry, cx: &AppCx) -> Stateful<Div> {
    let drag = FileDrag::new(entry.path.clone(), cx.app.clone());
    el.on_drag(drag, |drag: &FileDrag, offset, window, cx| {
        let (info, palette, paths) = match drag.app.upgrade() {
            Some(entity) => entity.read_with(&*cx, |app, _| {
                (
                    Some(app.drag_preview_info(&drag.pressed)),
                    app.palette,
                    app.drag_paths(&drag.pressed),
                )
            }),
            None => (
                None,
                Palette::for_mode(ThemeMode::Light),
                vec![drag.pressed.clone()],
            ),
        };
        if let Some(window_id) = x11_window_id(window) {
            crate::xdnd::start_drag(window_id, paths);
        }
        cx.new(|_| DragPreviewView {
            info,
            offset,
            palette,
        })
    })
}

fn attach_drop_target(el: Stateful<Div>, p: Palette, target: DropTarget) -> Stateful<Div> {
    let target_pred = target.clone();
    let target_drop = target;
    el.can_drop(move |value, window, cx| {
        if crate::xdnd::external_drag_active() {
            return false;
        }
        let Some(drag) = value.downcast_ref::<FileDrag>() else {
            return false;
        };
        if drag.paths.get().is_none() {
            let Some(entity) = drag.app.upgrade() else {
                return false;
            };
            let paths = entity.read_with(&*cx, |app, _| app.drag_paths(&drag.pressed));
            let _ = drag.paths.set(paths);
        }
        let Some(paths) = drag.paths.get() else {
            return false;
        };
        let mods = window.modifiers();
        let copy = mods.control && !mods.shift;
        drop_target_allows(paths, &target_pred, copy)
    })
    .drag_over::<FileDrag>(move |style, _drag: &FileDrag, _window, _cx| {
        style
            .bg(rgb(p.bg_selected))
            .border_1()
            .border_color(rgb(p.accent))
    })
    .on_drop(move |drag: &FileDrag, window, cx| {
        if crate::xdnd::external_drag_active() {
            return;
        }
        let target = target_drop.clone();
        let _ = drag
            .app
            .update(cx, |app, cx| app.drop_drag(drag, target, window, cx));
    })
}

fn place_drop_target(place: &Place) -> Option<DropTarget> {
    if place.kind == PlaceKind::Trash {
        Some(DropTarget::Trash)
    } else if place.mounted {
        Some(DropTarget::Folder(place.path.clone()))
    } else {
        None
    }
}

fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .text_color(rgb(color))
}

fn folder_icon_div_sized(p: Palette, size: f32) -> Div {
    let k = size / 16.0;
    div()
        .relative()
        .size(px(size))
        .flex_none()
        .child(
            div()
                .absolute()
                .left(px(1. * k))
                .top(px(2. * k))
                .w(px(6.5 * k))
                .h(px(3.5 * k))
                .rounded_t(px(2. * k))
                .bg(rgb(p.folder_back)),
        )
        .child(
            div()
                .absolute()
                .left(px(1. * k))
                .top(px(4. * k))
                .w(px(14. * k))
                .h(px(10. * k))
                .rounded(px(2. * k))
                .bg(rgb(p.folder_back)),
        )
        .child(
            div()
                .absolute()
                .left(px(1. * k))
                .top(px(5. * k))
                .w(px(14. * k))
                .h(px(9. * k))
                .rounded(px(2. * k))
                .bg(rgb(p.folder_front)),
        )
}

fn folder_icon(p: Palette) -> Div {
    folder_icon_div_sized(p, 16.0)
}

fn folder_icon_sized(p: Palette, size: f32, cx: &App) -> AnyElement {
    if let Some(image) = folder_icon_image(p, size, cx) {
        img(image)
            .w(px(size))
            .h(px(size))
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        folder_icon_div_sized(p, size).into_any_element()
    }
}

fn cursor_div(p: Palette) -> Div {
    div().w(px(1.)).h(px(16.)).flex_none().bg(rgb(p.accent))
}

thread_local! {
    static FILE_ICON_CACHE: RefCell<HashMap<(&'static str, u32), Arc<RenderImage>>> =
        RefCell::new(HashMap::new());
    static FOLDER_ICON_CACHE: RefCell<HashMap<(u32, u32, u32), Arc<RenderImage>>> =
        RefCell::new(HashMap::new());
}

fn file_icon_image(name: &'static str, px_size: f32, cx: &App) -> Option<Arc<RenderImage>> {
    let px = if px_size <= 24.0 {
        32
    } else {
        ((px_size.round() as u32).max(32).div_ceil(16)) * 16
    };
    FILE_ICON_CACHE.with(|cache| {
        if let Some(image) = cache.borrow().get(&(name, px)) {
            return Some(image.clone());
        }
        let bytes = crate::assets::icon_bytes(&format!("icons/{name}.svg"))?;
        let renderer = cx.svg_renderer();
        let parsed = renderer.parse_svg(bytes).ok()?;
        let image = renderer
            .render_parsed(
                &parsed,
                SvgSize::ExactSize(size(DevicePixels(px as i32), DevicePixels(px as i32))),
            )
            .ok()?;
        cache.borrow_mut().insert((name, px), image.clone());
        Some(image)
    })
}

fn folder_icon_image(p: Palette, px_size: f32, cx: &App) -> Option<Arc<RenderImage>> {
    let px = if px_size <= 24.0 {
        32
    } else {
        ((px_size.round().max(1.0) as u32).max(32).div_ceil(16)) * 16
    };
    let key = (p.folder_back, p.folder_front, px);
    FOLDER_ICON_CACHE.with(|cache| {
        let cached = cache.borrow().get(&key).cloned();
        if let Some(image) = cached {
            return Some(image);
        }
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path d="M1 5.5V4a2 2 0 0 1 2-2h2.5a2 2 0 0 1 2 2v1.5z" fill="#{back:06x}"/><rect x="1" y="4" width="14" height="10" rx="2" fill="#{back:06x}"/><rect x="1" y="5" width="14" height="9" rx="2" fill="#{front:06x}"/></svg>"##,
            back = p.folder_back,
            front = p.folder_front,
        );
        let renderer = cx.svg_renderer();
        let parsed = renderer.parse_svg(svg.as_bytes()).ok()?;
        let image = renderer
            .render_parsed(
                &parsed,
                SvgSize::ExactSize(size(DevicePixels(px as i32), DevicePixels(px as i32))),
            )
            .ok()?;
        let mut cache = cache.borrow_mut();
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(key, image.clone());
        Some(image)
    })
}

fn file_icon_element(entry: &Entry, p: Palette, cx: &App) -> AnyElement {
    if entry.is_dir() {
        folder_icon_sized(p, 16., cx)
    } else {
        file_icon_sized(entry, p, 16., cx)
    }
}

fn file_icon_sized(entry: &Entry, p: Palette, size: f32, cx: &App) -> AnyElement {
    if entry.is_dir() {
        folder_icon_sized(p, size, cx)
    } else if let Some(image) = file_icon_image(fs::file_icon(entry), size, cx) {
        img(image)
            .w(px(size))
            .h(px(size))
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        icon("document", size, p.icon_muted).into_any_element()
    }
}

fn file_thumb(
    entry: &Entry,
    size: f32,
    thumbs: &HashMap<PathBuf, ThumbState>,
    previews: bool,
) -> Option<AnyElement> {
    if !previews || thumbs.is_empty() {
        return None;
    }
    let Some(ThumbState::Ready(image)) = thumbs.get(&entry.path) else {
        return None;
    };
    Some(
        img(image.clone())
            .w(px(size))
            .h(px(size))
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
    )
}

fn sidebar_width(app: &FileManagerApp) -> f32 {
    if app.settings.sidebar_collapsed {
        SIDEBAR_RAIL_W
    } else {
        app.settings
            .sidebar_width
            .clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W)
    }
}

fn format_size_es(bytes: u64) -> String {
    format_size_es_shared(bytes).to_string()
}

fn format_size_pair(bytes: u64) -> String {
    if bytes < 1024 {
        fs::format_size_grouped(bytes)
    } else {
        format!(
            "{} ({})",
            fs::format_size(bytes),
            fs::format_size_grouped(bytes)
        )
    }
}

fn format_size_es_pair(bytes: u64) -> String {
    if bytes < 1024 {
        fs::format_size_grouped(bytes)
    } else {
        format!(
            "{} ({})",
            format_size_es(bytes),
            fs::format_size_grouped(bytes)
        )
    }
}

fn format_size_es_shared(bytes: u64) -> SharedString {
    if bytes < 1024 {
        return SharedString::from(format!("{bytes} bytes"));
    }
    let b = bytes as f64;
    let units = ["KB", "MB", "GB", "TB", "PB"];
    let mut value = b / 1024.0;
    let mut idx = 0;
    while value >= 1024.0 && idx < units.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    let decimals = if value < 10.0 {
        2
    } else if value < 100.0 || (value.fract() * 10.0).round() >= 0.5 {
        1
    } else {
        0
    };
    let mut raw_buf = [0u8; 48];
    let raw_total = raw_buf.len();
    let raw_len = {
        let mut cursor: &mut [u8] = &mut raw_buf;
        if write!(&mut cursor, "{value:.decimals$}").is_err() {
            return SharedString::from(fs::format_size(bytes).replace('.', ","));
        }
        raw_total - cursor.len()
    };
    let raw = &raw_buf[..raw_len];
    let (int_part, frac_part) = match raw.iter().position(|&c| c == b'.') {
        Some(i) => (&raw[..i], &raw[i + 1..]),
        None => (raw, &raw[raw.len()..]),
    };
    let mut out = [0u8; 64];
    let mut len = 0usize;
    for (i, &c) in int_part.iter().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 {
            out[len] = b'.';
            len += 1;
        }
        out[len] = c;
        len += 1;
    }
    if decimals > 0 && !frac_part.is_empty() {
        out[len] = b',';
        len += 1;
        out[len..len + frac_part.len()].copy_from_slice(frac_part);
        len += frac_part.len();
    }
    out[len] = b' ';
    len += 1;
    let unit = units[idx].as_bytes();
    out[len..len + unit.len()].copy_from_slice(unit);
    len += unit.len();
    for c in &mut out[..len] {
        if *c == b'.' {
            *c = b',';
        }
    }
    std::str::from_utf8(&out[..len])
        .map(SharedString::from)
        .unwrap_or_default()
}

fn format_date_shared(time: SystemTime) -> SharedString {
    let secs = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&secs, &mut tm);
    }
    let mut buf = [0u8; 32];
    let total = buf.len();
    let len = {
        let mut cursor: &mut [u8] = &mut buf;
        if write!(
            &mut cursor,
            "{:02}/{:02}/{:04} {:02}:{:02}",
            tm.tm_mday,
            tm.tm_mon + 1,
            tm.tm_year + 1900,
            tm.tm_hour,
            tm.tm_min
        )
        .is_err()
        {
            return SharedString::default();
        }
        total - cursor.len()
    };
    std::str::from_utf8(&buf[..len])
        .map(SharedString::from)
        .unwrap_or_default()
}

fn is_selected(selected: &HashSet<PathBuf>, path: &Path) -> bool {
    if selected.is_empty() {
        false
    } else if selected.len() == 1 {
        selected
            .iter()
            .next()
            .is_some_and(|selected_path| selected_path.as_path() == path)
    } else {
        selected.contains(path)
    }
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
            "disc" => 0x4CC2FF,
            "phone" => 0x3FB950,
            "share" => 0x4CC2FF,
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
            "disc" => 0x0078D4,
            "phone" => 0x107C10,
            "share" => 0x0078D4,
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

fn display_name(name: &str) -> &str {
    crate::ops::split_name_extension(name)
        .map(|(stem, _)| stem)
        .unwrap_or(name)
}

fn entry_name(entry: &Entry, show_extensions: bool) -> &str {
    if !show_extensions && !entry.is_dir() {
        display_name(&entry.name)
    } else {
        entry.name.as_str()
    }
}

fn user_name() -> String {
    std::env::var("USER")
        .ok()
        .filter(|name| !name.is_empty())
        .or_else(|| {
            places::home_dir()
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Inicio".to_string())
}

fn format_trash_date(raw: &str) -> String {
    let raw = raw.trim();
    if let Some((date, time)) = raw.split_once('T') {
        let date_parts: Vec<&str> = date.split('-').collect();
        let time_parts: Vec<&str> = time.split(':').collect();
        if date_parts.len() == 3 && time_parts.len() >= 2 {
            return format!(
                "{}/{}/{} {}:{}",
                date_parts[2], date_parts[1], date_parts[0], time_parts[0], time_parts[1]
            );
        }
    }
    raw.replace('T', " ")
}

fn display_location(location: &str) -> String {
    let trash = places::trash_dir();
    let path = Path::new(location);
    if let Ok(rest) = path.strip_prefix(&trash) {
        if rest.as_os_str().is_empty() {
            "Papelera de reciclaje".to_string()
        } else {
            format!("Papelera de reciclaje/{}", rest.display())
        }
    } else {
        location.to_string()
    }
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
        MenuAction::RestoreFromTrash => Some(("arrow_clockwise", "Restaurar")),
        MenuAction::Delete => Some(("delete", "Eliminar")),
        _ => None,
    }
}

fn quick_actions_for_menu(menu: &Menu) -> Vec<MenuAction> {
    let mut actions = Vec::new();
    for candidate in [
        MenuAction::Cut,
        MenuAction::Copy,
        MenuAction::Rename,
        MenuAction::Share,
        MenuAction::RestoreFromTrash,
        MenuAction::Delete,
    ] {
        if let Some(item) = menu
            .items
            .iter()
            .find(|item| same_action(&item.action, &candidate))
        {
            actions.push(item.action.clone());
        }
    }
    actions
}

fn quick_button_width(label: &str) -> f32 {
    (label.chars().count() as f32 * 5.8 + 16.0).max(MENU_QUICK_W)
}

fn menu_has_top_row(menu: &Menu) -> bool {
    menu.items.iter().any(|item| is_quick_action(&item.action))
}

struct MenuLayout {
    x: f32,
    y: f32,
    width: f32,
    item_tops: Vec<(usize, f32)>,
}

fn menu_size(menu: &Menu) -> (f32, f32) {
    let top = menu_has_top_row(menu);
    let mut width: f32 = if top {
        let mut w = 8.0;
        for action in quick_actions_for_menu(menu) {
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

fn submenu_position(
    root_x: f32,
    root_width: f32,
    menu_width: f32,
    parent_top: f32,
    menu_height: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> (f32, f32) {
    let margin = 4.0;
    let right_x = root_x + root_width;
    let left_x = root_x - menu_width;
    let max_x = (viewport_width - menu_width - margin).max(margin);
    let x = if right_x <= max_x {
        right_x.max(margin)
    } else if left_x >= margin {
        left_x
    } else {
        right_x.clamp(margin, max_x)
    };
    let max_y = (viewport_height - menu_height - margin).max(margin);
    let y = parent_top.clamp(margin, max_y);
    (x, y)
}

fn text_with_cursor(
    text: &str,
    cursor: usize,
    selection: Option<(usize, usize)>,
    p: Palette,
) -> Vec<AnyElement> {
    text_with_cursor_opt(text, Some(cursor), selection, p)
}

fn text_with_cursor_opt(
    text: &str,
    cursor: Option<usize>,
    selection: Option<(usize, usize)>,
    p: Palette,
) -> Vec<AnyElement> {
    let len = text.len();
    let cursor = cursor.map(|cursor| cursor.min(len));
    let sel = selection.and_then(|(start, end)| {
        let start = start.min(len);
        let end = end.min(len);
        if start < end {
            Some((start, end))
        } else {
            None
        }
    });
    let mut bounds = vec![0usize, len];
    if let Some(cursor) = cursor {
        bounds.push(cursor);
    }
    if let Some((start, end)) = sel {
        bounds.push(start);
        bounds.push(end);
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut out: Vec<AnyElement> = Vec::new();
    for pair in bounds.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if cursor == Some(a) {
            out.push(cursor_div(p).into_any_element());
        }
        if a == b {
            continue;
        }
        let chunk = text[a..b].to_string();
        let selected = sel.is_some_and(|(start, end)| a >= start && b <= end);
        let mut span = div().flex_none().whitespace_nowrap().child(chunk);
        if selected {
            span = span
                .bg(rgb(p.accent))
                .text_color(rgb(p.accent_text))
                .rounded(px(2.));
        }
        out.push(span.into_any_element());
    }
    if cursor == Some(len) {
        out.push(cursor_div(p).into_any_element());
    }
    out
}

fn char_index_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

fn text_window(
    text: &str,
    cursor: usize,
    selection: Option<(usize, usize)>,
    max_chars: usize,
) -> (String, usize, Option<(usize, usize)>) {
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let total_chars = text.chars().count();
    let max_chars = max_chars.max(1);
    if total_chars <= max_chars {
        return (text.to_string(), cursor, selection);
    }
    let cursor_char = text[..cursor].chars().count();
    let start_char = if cursor_char < max_chars {
        0
    } else if cursor_char >= total_chars - 1 {
        total_chars - max_chars
    } else {
        (cursor_char - max_chars / 2).min(total_chars - max_chars)
    };
    let end_char = start_char + max_chars;
    let start_byte = char_index_to_byte(text, start_char);
    let end_byte = char_index_to_byte(text, end_char);
    let window = text[start_byte..end_byte].to_string();
    let adjusted_cursor = cursor.saturating_sub(start_byte).min(window.len());
    let adjusted_selection = selection.and_then(|(start, end)| {
        let start = start.min(text.len()).max(start_byte);
        let end = end.min(text.len()).min(end_byte);
        if start < end {
            Some((start - start_byte, end - start_byte))
        } else {
            None
        }
    });
    (window, adjusted_cursor, adjusted_selection)
}

pub(crate) const RENAME_TEXT_SIZE: f32 = 14.0;
pub(crate) const RENAME_ICON_TEXT_SIZE: f32 = 12.0;
pub(crate) const RENAME_ICON_LINE_HEIGHT: f32 = 15.0;
const RENAME_ICON_PAD_X: f32 = 4.0;
const RENAME_ICON_PAD_Y: f32 = 2.0;
pub(crate) const RENAME_ICON_MAX_LINES: usize = 3;
const RENAME_CHROME_W: f32 = 16.0;
const RENAME_WIDTH_SLACK: f32 = 4.0;
const RENAME_ICON_WIDTH_SLACK: f32 = 1.0;

#[cfg(test)]
fn rename_char_width(ch: char) -> f32 {
    rename_char_width_sized(ch, RENAME_TEXT_SIZE)
}

pub(crate) fn rename_char_width_sized(ch: char, text_size: f32) -> f32 {
    const LOWER: [f32; 26] = [
        0.509, 0.588, 0.462, 0.589, 0.523, 0.313, 0.589, 0.566, 0.242, 0.242, 0.497, 0.242, 0.861,
        0.566, 0.586, 0.588, 0.589, 0.348, 0.424, 0.339, 0.566, 0.479, 0.723, 0.459, 0.484, 0.452,
    ];
    const UPPER: [f32; 26] = [
        0.645, 0.573, 0.619, 0.701, 0.506, 0.488, 0.686, 0.710, 0.266, 0.357, 0.580, 0.471, 0.898,
        0.748, 0.754, 0.560, 0.754, 0.598, 0.531, 0.524, 0.687, 0.621, 0.934, 0.590, 0.553, 0.570,
    ];
    let factor = if ch.is_ascii() {
        match ch {
            'a'..='z' => LOWER[ch as usize - 'a' as usize],
            'A'..='Z' => UPPER[ch as usize - 'A' as usize],
            '0'..='9' => 0.539,
            ' ' => 0.274,
            '!' => 0.284,
            '"' => 0.392,
            '#' => 0.591,
            '$' => 0.539,
            '%' => 0.818,
            '&' => 0.800,
            '\'' => 0.230,
            '(' | ')' | '[' | ']' | '{' | '}' => 0.302,
            '*' => 0.417,
            '+' | '<' | '=' | '>' | '^' | '~' => 0.684,
            ',' | '.' | ':' | ';' => 0.217,
            '-' => 0.400,
            '/' => 0.390,
            '?' => 0.448,
            '@' => 0.955,
            '\\' => 0.379,
            '_' => 0.415,
            '`' => 0.268,
            '|' => 0.239,
            _ => 0.6,
        }
    } else if (ch as u32) >= 0x2E80 {
        1.0
    } else {
        0.60
    };
    factor * text_size
}

fn rename_text_window(
    text: &str,
    cursor: usize,
    selection: Option<(usize, usize)>,
    max_width: f32,
) -> (String, usize, Option<(usize, usize)>, usize, usize) {
    rename_text_window_sized(text, cursor, selection, max_width, RENAME_TEXT_SIZE)
}

pub(crate) fn rename_text_window_sized(
    text: &str,
    cursor: usize,
    selection: Option<(usize, usize)>,
    max_width: f32,
    text_size: f32,
) -> (String, usize, Option<(usize, usize)>, usize, usize) {
    let mut cursor = cursor.min(text.len());
    while cursor > 0 && !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let total = chars.len();
    if total == 0 {
        return (String::new(), 0, None, 0, 0);
    }
    let slack = if text_size < RENAME_TEXT_SIZE {
        RENAME_ICON_WIDTH_SLACK
    } else {
        RENAME_WIDTH_SLACK
    };
    let max_width = (max_width - slack).max(24.0);
    let widths: Vec<f32> = chars
        .iter()
        .map(|(_, ch)| rename_char_width_sized(*ch, text_size))
        .collect();
    let caret_w = 1.0;
    let total_width: f32 = widths.iter().sum::<f32>() + caret_w;
    let cursor_char = text[..cursor].chars().count();
    let (start_char, end_char) = if total_width <= max_width {
        (0, total)
    } else if cursor_char >= total {
        let budget = (max_width - caret_w).max(1.0);
        let mut used = 0.0;
        let mut start = total;
        while start > 0 && used + widths[start - 1] <= budget {
            start -= 1;
            used += widths[start];
        }
        (start, total)
    } else if cursor_char == 0 {
        let budget = (max_width - caret_w).max(1.0);
        let mut used = 0.0;
        let mut end = 0;
        while end < total && used + widths[end] <= budget {
            used += widths[end];
            end += 1;
        }
        if end == 0 {
            end = 1;
        }
        (0, end)
    } else {
        let budget = (max_width - caret_w).max(1.0);
        let left_budget = budget * 0.45;
        let mut left_used = 0.0;
        let mut start = cursor_char;
        while start > 0 && left_used + widths[start - 1] <= left_budget {
            start -= 1;
            left_used += widths[start];
        }
        let mut used = left_used;
        let mut end = cursor_char;
        while end < total && used + widths[end] <= budget {
            used += widths[end];
            end += 1;
        }
        if end == cursor_char && end < total {
            end += 1;
            used += widths[end - 1];
        }
        if end == total {
            while start > 0 && used + widths[start - 1] <= budget {
                start -= 1;
                used += widths[start];
            }
        }
        (start, end)
    };
    let start_byte = chars.get(start_char).map_or(text.len(), |(byte, _)| *byte);
    let end_byte = chars.get(end_char).map_or(text.len(), |(byte, _)| *byte);
    let window = text[start_byte..end_byte].to_string();
    let adjusted_cursor = cursor.saturating_sub(start_byte).min(window.len());
    let adjusted_selection = selection.and_then(|(start, end)| {
        let start = start.min(text.len()).max(start_byte);
        let end = end.min(text.len()).min(end_byte);
        if start < end {
            Some((start - start_byte, end - start_byte))
        } else {
            None
        }
    });
    (
        window,
        adjusted_cursor,
        adjusted_selection,
        start_byte,
        end_byte,
    )
}

pub(crate) fn rename_byte_at_x(text: &str, start_byte: usize, end_byte: usize, x: f32) -> usize {
    rename_byte_at_x_sized(text, start_byte, end_byte, x, RENAME_TEXT_SIZE)
}

pub(crate) fn rename_byte_at_x_sized(
    text: &str,
    start_byte: usize,
    end_byte: usize,
    x: f32,
    text_size: f32,
) -> usize {
    let mut start = start_byte.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = end_byte.min(text.len()).max(start);
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    if start >= end {
        return start;
    }
    if x <= 0.0 {
        return start;
    }
    let mut used = 0.0;
    for (offset, ch) in text[start..end].char_indices() {
        let width = rename_char_width_sized(ch, text_size);
        if x < used + width * 0.5 {
            return start + offset;
        }
        used += width;
    }
    end
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RenameLine {
    pub start: usize,
    pub end: usize,
}

pub(crate) fn rename_layout(text: &str, max_width: f32, text_size: f32) -> Vec<RenameLine> {
    let budget = (max_width - 1.0).max(24.0);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    let mut width = 0.0f32;
    let mut last_break: Option<usize> = None;
    let mut i = 0usize;
    while i < chars.len() {
        let (_, ch) = chars[i];
        let w = rename_char_width_sized(ch, text_size);
        if i > line_start && width + w > budget {
            let break_at = last_break
                .filter(|&b| b > line_start && b <= i)
                .unwrap_or(i);
            let start_byte = chars[line_start].0;
            let end_byte = chars.get(break_at).map_or(text.len(), |(byte, _)| *byte);
            lines.push(RenameLine {
                start: start_byte,
                end: end_byte,
            });
            line_start = break_at;
            i = break_at;
            width = 0.0;
            last_break = None;
            continue;
        }
        width += w;
        i += 1;
        if ch == ' ' {
            last_break = Some(i);
        }
        if i == chars.len() {
            let start_byte = chars.get(line_start).map_or(text.len(), |(byte, _)| *byte);
            lines.push(RenameLine {
                start: start_byte,
                end: text.len(),
            });
        }
    }
    if lines.is_empty() {
        lines.push(RenameLine { start: 0, end: 0 });
    }
    lines
}

pub(crate) fn rename_line_for_cursor(lines: &[RenameLine], cursor: usize) -> usize {
    lines
        .iter()
        .position(|line| cursor <= line.end)
        .unwrap_or(lines.len().saturating_sub(1))
}

pub(crate) fn rename_first_visible_line(line_count: usize, cursor_line: usize) -> usize {
    if line_count <= RENAME_ICON_MAX_LINES {
        0
    } else {
        cursor_line
            .saturating_sub(RENAME_ICON_MAX_LINES - 1)
            .min(line_count - RENAME_ICON_MAX_LINES)
    }
}

fn rename_box(
    rename: &RenameState,
    p: Palette,
    available_width: f32,
    full_width: bool,
    cx: &AppCx,
) -> Stateful<Div> {
    if rename.multiline {
        return rename_box_multiline(rename, p, available_width, cx);
    }
    let measured = f32::from(rename.text_bounds.get().size.width);
    let content_width = if measured > 0.0 {
        measured
    } else {
        (available_width - RENAME_CHROME_W).max(24.0)
    };
    let (visible, cursor, selection, start_byte, end_byte) = rename_text_window_sized(
        &rename.text,
        rename.cursor,
        rename.selection,
        content_width,
        rename.text_size,
    );
    rename.view_start.set(start_byte);
    rename.view_end.set(end_byte);
    let bounds = rename.text_bounds.clone();
    let probe = canvas(
        move |bounds_rect, _, _| bounds.set(bounds_rect),
        |_, _, _, _| {},
    );
    let text_area = div()
        .relative()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(probe.absolute().top_0().left_0().size_full())
        .children(text_with_cursor(&visible, cursor, selection, p));
    div()
        .id("rename-box")
        .flex()
        .items_center()
        .h(px(24.))
        .px(px(5.))
        .min_w_0()
        .when(full_width, |el| el.w(px(available_width)).flex_none())
        .when(!full_width, |el| el.flex_1())
        .rounded(px(4.))
        .text_size(px(rename.text_size))
        .text_color(rgb(p.text))
        .bg(rgb(p.bg_input))
        .border_1()
        .border_color(rgb(p.accent))
        .overflow_hidden()
        .cursor_text()
        .child(text_area)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                app.rename_mouse_down(event, cx);
            }),
        )
        .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
            app.rename_mouse_drag(event, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| app.rename_mouse_up(cx)),
        )
}

fn icon_glyph_with_rename(glyph: f32, inner_h: f32, field_h: f32) -> f32 {
    glyph.min((inner_h - field_h - 4.0).max(32.0))
}

fn rename_box_multiline(
    rename: &RenameState,
    p: Palette,
    available_width: f32,
    cx: &AppCx,
) -> Stateful<Div> {
    let content_width = (available_width - 2.0 * RENAME_ICON_PAD_X - 2.0).max(24.0);
    let lines = rename_layout(&rename.text, content_width, rename.text_size);
    let cursor = rename.cursor.min(rename.text.len());
    let cursor_line = rename_line_for_cursor(&lines, cursor);
    let first_line = rename_first_visible_line(lines.len(), cursor_line);
    let last_line = (first_line + RENAME_ICON_MAX_LINES).min(lines.len());
    rename
        .view_start
        .set(lines.get(first_line).map_or(0, |line| line.start));
    rename.view_end.set(
        lines
            .get(last_line.saturating_sub(1))
            .map_or(0, |line| line.end),
    );
    let bounds = rename.text_bounds.clone();
    let probe = canvas(
        move |bounds_rect, _, _| bounds.set(bounds_rect),
        |_, _, _, _| {},
    );
    let mut rows: Vec<AnyElement> = Vec::with_capacity(last_line - first_line);
    for (offset, line) in lines[first_line..last_line].iter().enumerate() {
        let line_ix = first_line + offset;
        let slice = &rename.text[line.start..line.end];
        let local_cursor = if line_ix == cursor_line {
            Some(cursor.saturating_sub(line.start).min(slice.len()))
        } else {
            None
        };
        let local_selection = rename.selection.and_then(|(start, end)| {
            let start = start.max(line.start);
            let end = end.min(line.end);
            if start < end {
                Some((start - line.start, end - line.start))
            } else {
                None
            }
        });
        rows.push(
            div()
                .flex()
                .items_center()
                .w_full()
                .h(px(RENAME_ICON_LINE_HEIGHT))
                .flex_none()
                .overflow_hidden()
                .children(text_with_cursor_opt(
                    slice,
                    local_cursor,
                    local_selection,
                    p,
                ))
                .into_any_element(),
        );
    }
    let text_area = div()
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .child(probe.absolute().top_0().left_0().size_full())
        .children(rows);
    div()
        .id("rename-box")
        .flex()
        .flex_col()
        .justify_center()
        .min_h(px(RENAME_ICON_LINE_HEIGHT + 6.0))
        .px(px(RENAME_ICON_PAD_X))
        .py(px(RENAME_ICON_PAD_Y))
        .w(px(available_width))
        .flex_none()
        .rounded(px(4.))
        .text_size(px(rename.text_size))
        .line_height(px(RENAME_ICON_LINE_HEIGHT))
        .text_color(rgb(p.text))
        .bg(rgb(p.bg_input))
        .border_1()
        .border_color(rgb(p.accent))
        .overflow_hidden()
        .cursor_text()
        .child(text_area)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                app.rename_mouse_down(event, cx);
            }),
        )
        .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
            app.rename_mouse_drag(event, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| app.rename_mouse_up(cx)),
        )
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

fn props_section_title(p: Palette, title: &'static str) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p.text_secondary))
        .child(title)
}

fn props_row(label: &'static str, p: Palette, value: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .py(px(1.))
        .child(
            div()
                .w(px(112.))
                .flex_none()
                .text_sm()
                .text_color(rgb(p.text_secondary))
                .child(label),
        )
        .child(div().flex_1().min_w_0().text_sm().child(value))
}

fn props_divider(p: Palette) -> Div {
    div().h(px(1.)).flex_none().bg(rgb(p.separator))
}

fn perm_box(p: Palette, checked: bool) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(20.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .when(checked, |el| {
            el.bg(rgb(p.accent_fill))
                .border_color(rgb(p.accent_fill))
                .child(icon("checkmark", 12., p.accent_text))
        })
        .when(!checked, |el| {
            el.bg(rgb(p.bg_input)).border_color(rgb(p.border_strong))
        })
}

fn props_icon(
    icon_name: &'static str,
    is_dir: bool,
    size: f32,
    p: Palette,
    cx: &App,
) -> AnyElement {
    if is_dir {
        folder_icon_sized(p, size, cx)
    } else if let Some(image) = file_icon_image(icon_name, size, cx) {
        img(image)
            .w(px(size))
            .h(px(size))
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        icon("document", size, p.icon_muted).into_any_element()
    }
}

struct EffectiveColumns {
    name: f32,
    location: f32,
    modified: f32,
    kind: f32,
    size: f32,
    total: f32,
    show_location: bool,
    max_scroll: f32,
    h_scroll: f32,
}

fn effective_columns(app: &FileManagerApp, list_w: f32) -> EffectiveColumns {
    let tab = app.tab();
    let searching = tab.searching;
    let widths = app.column_widths;
    let location = clamp_column_width(ColumnId::Location, widths.location);
    let modified = clamp_column_width(ColumnId::Modified, widths.modified);
    let kind = clamp_column_width(ColumnId::Kind, widths.kind);
    let size = clamp_column_width(ColumnId::Size, widths.size);
    let fixed = modified + kind + size + if searching { location } else { 0.0 };
    let name = match widths.name {
        Some(width) => clamp_column_width(ColumnId::Name, width),
        None => (list_w - fixed).max(COL_NAME_MIN),
    };
    let total = name + fixed;
    let max_scroll = (total - list_w).max(0.0);
    let h_scroll = tab.h_scroll.clamp(0.0, max_scroll);
    app.h_scroll_max.set(max_scroll);
    EffectiveColumns {
        name,
        location,
        modified,
        kind,
        size,
        total,
        show_location: searching,
        max_scroll,
        h_scroll,
    }
}

fn estimate_char_width(ch: char, font_size: f32) -> f32 {
    let factor = match ch {
        'i' | 'l' | 'I' | '1' | '|' | '.' | ',' | ':' | ';' | '!' | '\'' => 0.32,
        'm' | 'w' | 'M' | 'W' => 0.86,
        ' ' => 0.28,
        c if c.is_ascii_uppercase() => 0.68,
        c if c.is_ascii_digit() => 0.56,
        c if c.is_ascii() => 0.52,
        _ => 0.62,
    };
    factor * font_size
}

fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| estimate_char_width(ch, font_size))
        .sum()
}

fn auto_fit_column_width(app: &FileManagerApp, column: ColumnId) -> f32 {
    let tab = app.tab();
    match column {
        ColumnId::Name => {
            let mut widest = estimate_text_width("Nombre", 12.5);
            for &ix in &tab.visible {
                if let Some(entry) = tab.entries.get(ix) {
                    let text = entry_name(entry, tab.show_extensions);
                    widest = widest.max(estimate_text_width(text, 13.5));
                }
            }
            clamp_column_width(ColumnId::Name, widest + 56.0)
        }
        ColumnId::Location => {
            let mut widest = estimate_text_width("Ubicación", 12.5);
            for &ix in &tab.visible {
                if let Some(entry) = tab.entries.get(ix) {
                    let location = display_location(&entry.location);
                    widest = widest.max(estimate_text_width(&location, 12.0));
                }
            }
            clamp_column_width(ColumnId::Location, widest + 28.0)
        }
        ColumnId::Modified => {
            let mut widest = estimate_text_width("Fecha de modificación", 12.5);
            for &ix in &tab.visible {
                if let Some(entry) = tab.entries.get(ix)
                    && let Some(time) = entry.modified
                {
                    let text = format_date_shared(time);
                    widest = widest.max(estimate_text_width(text.as_str(), 12.0));
                }
            }
            clamp_column_width(ColumnId::Modified, widest + 28.0)
        }
        ColumnId::Kind => {
            let mut widest = estimate_text_width("Tipo", 12.5);
            for &ix in &tab.visible {
                if let Some(entry) = tab.entries.get(ix) {
                    let label = file_kind::describe_entry_details_quick(entry);
                    widest = widest.max(estimate_text_width(&label, 12.0));
                }
            }
            clamp_column_width(ColumnId::Kind, widest + 28.0)
        }
        ColumnId::Size => {
            let mut widest = estimate_text_width("Tamaño", 12.5);
            for &ix in &tab.visible {
                if let Some(entry) = tab.entries.get(ix)
                    && !entry.is_dir()
                {
                    let text = format_size_es_shared(entry.size);
                    widest = widest.max(estimate_text_width(text.as_str(), 12.0));
                }
            }
            clamp_column_width(ColumnId::Size, widest + 28.0)
        }
    }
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
                .tooltip(tooltip("Cerrar", p))
                .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                .active(|s| s.bg(rgb(p.bg_menu_pressed)))
                .on_mouse_down(MouseButton::Left, on_close)
                .child(icon("dismiss", 16., p.icon_muted)),
        )
}

fn pattern_checkbox(
    p: Palette,
    id: &'static str,
    label: &'static str,
    checked: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_down)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .flex_none()
                .rounded(px(3.))
                .border_1()
                .border_color(rgb(if checked { p.accent } else { p.border_strong }))
                .bg(rgb(if checked { p.accent_fill } else { p.bg_input }))
                .when(checked, |el| {
                    el.child(icon("checkmark", 10., p.accent_text))
                }),
        )
        .child(div().text_sm().child(label))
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
        .occlude()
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
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(children)
}

fn status_menu_button(
    p: Palette,
    id: &'static str,
    label: &'static str,
    bounds: BoundsCell,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap(px(4.))
        .h(px(24.))
        .px(px(8.))
        .flex_none()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(p.bg_button_hover)))
        .active(|s| s.bg(rgb(p.bg_button_pressed)))
        .on_mouse_down(MouseButton::Left, on_down)
        .child(bounds_probe(bounds))
        .child(div().text_xs().child(label))
        .child(icon("chevron_down", 10., p.icon_muted))
}

#[derive(Clone)]
struct SidebarDrag;

#[derive(Clone, Copy)]
struct ColumnDrag;

#[derive(Clone)]
struct HScrollDrag {
    bounds: BoundsCell,
    max_scroll: f32,
    thumb_w: f32,
    grab: Rc<Cell<f32>>,
}

#[derive(Clone)]
struct TabPanelScrollDrag {
    bounds: BoundsCell,
    max_scroll: f32,
    thumb_h: f32,
    grab: Rc<Cell<f32>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    SidebarWidth,
    IconSize,
}

#[derive(Clone)]
struct SliderDrag {
    bounds: BoundsCell,
    kind: SliderKind,
}

fn settings_toggle(
    p: Palette,
    id: impl Into<ElementId>,
    checked: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .flex_none()
        .rounded(px(10.))
        .bg(rgb(if checked { p.accent_fill } else { p.bg_input }))
        .border_1()
        .border_color(rgb(if checked {
            p.accent_fill
        } else {
            p.border_strong
        }))
        .cursor_pointer()
        .hover(|s| {
            s.border_color(rgb(if checked {
                p.accent_fill_hover
            } else {
                p.border_input_hover
            }))
        })
        .active(|s| s.opacity(0.85))
        .on_mouse_down(MouseButton::Left, on_down)
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(if checked { 18. } else { 2. }))
                .size(px(14.))
                .rounded(px(7.))
                .bg(rgb(if checked {
                    p.accent_text
                } else {
                    p.text_secondary
                })),
        )
}

fn settings_segment(
    p: Palette,
    id: impl Into<ElementId>,
    label: &'static str,
    selected: bool,
    on_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(10.))
        .flex_none()
        .rounded(px(4.))
        .text_xs()
        .cursor_pointer()
        .when(selected, |el| {
            el.bg(rgb(p.accent_fill))
                .text_color(rgb(p.accent_text))
                .hover(|s| s.bg(rgb(p.accent_fill_hover)))
                .active(|s| s.bg(rgb(p.accent_fill_pressed)))
        })
        .when(!selected, |el| {
            el.bg(rgb(p.bg_input))
                .border_1()
                .border_color(rgb(p.border_strong))
                .text_color(rgb(p.text))
                .hover(|s| s.bg(rgb(p.bg_button_hover)))
                .active(|s| s.bg(rgb(p.bg_button_pressed)))
        })
        .on_mouse_down(MouseButton::Left, on_down)
        .child(label)
}

fn settings_row(p: Palette, label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .h(px(36.))
        .child(div().text_sm().text_color(rgb(p.text)).child(label))
        .child(control)
}

fn settings_section_title(p: Palette, title: &'static str) -> Div {
    div()
        .pt(px(10.))
        .pb(px(2.))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p.text))
        .child(title)
}

struct AppCx {
    app: WeakEntity<FileManagerApp>,
}

impl AppCx {
    fn listener<E: ?Sized>(
        &self,
        listener: impl Fn(&mut FileManagerApp, &E, &mut Window, &mut Context<FileManagerApp>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let app = self.app.clone();
        move |event: &E, window: &mut Window, cx: &mut App| {
            let _ = app.update(cx, |app, cx| listener(app, event, window, cx));
        }
    }
}

#[derive(Default)]
struct RowCache {
    name: SharedString,
    modified_key: Option<SystemTime>,
    modified: SharedString,
    size_key: Option<u64>,
    size: SharedString,
}

struct RowPaint<'a> {
    focused: bool,
    hovered: bool,
    app: &'a App,
    cache: &'a mut RowCache,
}

struct RowView {
    app: WeakEntity<FileManagerApp>,
    visible_ix: usize,
    hovered: bool,
    hover_gen: u64,
    hover_epoch: Rc<Cell<u64>>,
    cache: RowCache,
}

impl Render for RowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let row_cx = AppCx {
            app: self.app.clone(),
        };
        let ix = self.visible_ix;
        let focused = window.is_window_active();
        let hovered = self.hovered;
        let cache = &mut self.cache;
        let element = app_entity.read_with(cx, |app, cx| {
            let view_mode = app.tab().view_mode;
            let width = list_viewport_width(app, window);
            let paint = RowPaint {
                focused,
                hovered,
                app: cx,
                cache,
            };
            match view_mode {
                ViewMode::Details => app.render_row(ix, width, &row_cx, paint),
                ViewMode::List => app.render_list_row(ix, width, &row_cx, paint),
                _ => {
                    let columns = app.columns_for(view_mode, width).max(1);
                    let (_, cell_h) = app.cell_size_for(view_mode);
                    let cell_w = width / columns as f32;
                    app.render_icon_cell(ix, (cell_w, cell_h), &row_cx, paint)
                }
            }
        });
        element
            .on_scroll(cx.listener(|row, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(24.));
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                let amount = if dx.abs() > 0.01 {
                    dx
                } else if event.modifiers.shift {
                    dy
                } else {
                    0.0
                };
                if amount.abs() > 0.01 {
                    let _ = row
                        .app
                        .update(cx, |app, cx| app.scroll_horizontal(amount, cx));
                    cx.stop_propagation();
                }
            }))
            .on_hover(cx.listener(|row, hovered: &bool, _, cx| {
                if *hovered {
                    if row.hovered {
                        return;
                    }
                    row.hover_gen = row.hover_gen.wrapping_add(1);
                    let generation = row.hover_gen;
                    let epoch = row.hover_epoch.get();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(25))
                            .await;
                        let _ = this.update(cx, |row, cx| {
                            if row.hover_gen == generation
                                && row.hover_epoch.get() == epoch
                                && !row.hovered
                            {
                                row.hovered = true;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                } else {
                    row.hover_gen = row.hover_gen.wrapping_add(1);
                    if row.hovered {
                        row.hovered = false;
                        cx.notify();
                    }
                }
            }))
            .into_any_element()
    }
}

struct TitlebarView {
    app: WeakEntity<FileManagerApp>,
}

impl Render for TitlebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let app_cx = AppCx {
            app: self.app.clone(),
        };
        app_entity.read_with(cx, |app, _| {
            app.render_titlebar(window, &app_cx).into_any_element()
        })
    }
}

struct AddressbarView {
    app: WeakEntity<FileManagerApp>,
}

impl Render for AddressbarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let app_cx = AppCx {
            app: self.app.clone(),
        };
        app_entity.read_with(cx, |app, _| {
            app.render_addressbar(window, &app_cx).into_any_element()
        })
    }
}

struct SidebarView {
    app: WeakEntity<FileManagerApp>,
}

impl Render for SidebarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let app_cx = AppCx {
            app: self.app.clone(),
        };
        app_entity.read_with(cx, |app, _| app.render_sidebar(&app_cx).into_any_element())
    }
}

struct StatusbarView {
    app: WeakEntity<FileManagerApp>,
}

impl Render for StatusbarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let app_cx = AppCx {
            app: self.app.clone(),
        };
        app_entity.read_with(cx, |app, _| {
            app.render_statusbar(&app_cx).into_any_element()
        })
    }
}

fn list_viewport_width(app: &FileManagerApp, window: &Window) -> f32 {
    let panes = if app.details_pane {
        DETAILS_PANE_W
    } else {
        0.0
    } + if app.preview_pane {
        PREVIEW_PANE_W
    } else {
        0.0
    };
    (f32::from(window.viewport_size().width) - sidebar_width(app) - panes - SCROLLBAR_GUTTER)
        .max(0.0)
}

fn row_view(
    rows: &Rc<RefCell<HashMap<usize, Entity<RowView>>>>,
    app: &WeakEntity<FileManagerApp>,
    hover_epoch: &Rc<Cell<u64>>,
    cx: &mut App,
    visible_ix: usize,
) -> Entity<RowView> {
    let mut rows = rows.borrow_mut();
    if let Some(view) = rows.get(&visible_ix) {
        return view.clone();
    }
    let view = cx.new(|_| RowView {
        app: app.clone(),
        visible_ix,
        hovered: false,
        hover_gen: 0,
        hover_epoch: hover_epoch.clone(),
        cache: RowCache::default(),
    });
    rows.insert(visible_ix, view.clone());
    if rows.len() > 512 {
        rows.retain(|ix, _| ix.abs_diff(visible_ix) <= 256);
    }
    view
}

struct FileList {
    app: WeakEntity<FileManagerApp>,
    rows: Rc<RefCell<HashMap<usize, Entity<RowView>>>>,
    hover_epoch: Rc<Cell<u64>>,
    h_drag_grab: Rc<Cell<f32>>,
}

impl FileList {
    fn new(app: WeakEntity<FileManagerApp>) -> Self {
        Self {
            app,
            rows: Rc::new(RefCell::new(HashMap::new())),
            hover_epoch: Rc::new(Cell::new(0)),
            h_drag_grab: Rc::new(Cell::new(0.0)),
        }
    }

    fn render_list_header(&self, app: &FileManagerApp, list_w: f32, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let cols = effective_columns(app, list_w);
        let mut inner = div()
            .flex()
            .items_center()
            .h_full()
            .flex_none()
            .w(px(cols.total))
            .ml(px(-cols.h_scroll))
            .child(self.header_cell(
                app,
                "Nombre",
                Some(SortKey::Name),
                ColumnId::Name,
                cols.name,
                false,
                cx,
            ));
        if cols.show_location {
            inner = inner.child(self.header_cell(
                app,
                "Ubicación",
                None,
                ColumnId::Location,
                cols.location,
                false,
                cx,
            ));
        }
        inner = inner
            .child(self.header_cell(
                app,
                "Fecha de modificación",
                Some(SortKey::Modified),
                ColumnId::Modified,
                cols.modified,
                false,
                cx,
            ))
            .child(self.header_cell(
                app,
                "Tipo",
                Some(SortKey::Type),
                ColumnId::Kind,
                cols.kind,
                false,
                cx,
            ))
            .child(self.header_cell(
                app,
                "Tamaño",
                Some(SortKey::Size),
                ColumnId::Size,
                cols.size,
                true,
                cx,
            ));
        div()
            .relative()
            .flex()
            .items_center()
            .h(px(LIST_HEADER_H))
            .w(px(list_w))
            .flex_none()
            .overflow_hidden()
            .bg(rgb(p.bg_content))
            .text_color(rgb(p.text_secondary))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(24.));
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                let amount = if dx.abs() > 0.01 {
                    dx
                } else if event.modifiers.shift {
                    dy
                } else {
                    0.0
                };
                if amount.abs() > 0.01 {
                    let handled = this
                        .app
                        .update(cx, |app, cx| app.scroll_horizontal(amount, cx))
                        .unwrap_or(false);
                    if handled {
                        cx.stop_propagation();
                    }
                }
            }))
            .child(inner)
    }

    fn render_hscrollbar(
        &self,
        app: &FileManagerApp,
        list_w: f32,
        cols: &EffectiveColumns,
        cx: &Context<Self>,
    ) -> Div {
        let p = app.palette;
        let track_w = (list_w - 8.0).max(1.0);
        let visible_ratio = if cols.total > 0.0 {
            ((cols.total - cols.max_scroll) / cols.total).clamp(0.08, 1.0)
        } else {
            1.0
        };
        let thumb_w = (track_w * visible_ratio).clamp(28.0, track_w);
        let travel = (track_w - thumb_w).max(0.0);
        let thumb_left = if cols.max_scroll > 0.0 && travel > 0.0 {
            (cols.h_scroll / cols.max_scroll).clamp(0.0, 1.0) * travel
        } else {
            0.0
        };
        let track_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_bounds = track_bounds.clone();
        let drag_bounds = track_bounds.clone();
        let thumb_bounds = track_bounds.clone();
        let click_bounds = track_bounds.clone();
        let grab = self.h_drag_grab.clone();
        let grab_down = grab.clone();
        let grab_drag = grab.clone();
        let max_scroll = cols.max_scroll;
        let thumb = div()
            .id("hscroll-thumb")
            .absolute()
            .top(px(2.))
            .bottom(px(2.))
            .left(px(thumb_left))
            .w(px(thumb_w))
            .rounded(px(4.))
            .bg(rgb(p.scrollbar))
            .hover(|s| s.bg(rgb(p.scrollbar_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let bounds = thumb_bounds.get();
                    let track_left = f32::from(bounds.origin.x);
                    grab_down.set(f32::from(event.position.x) - track_left - thumb_left);
                }),
            )
            .on_drag(
                HScrollDrag {
                    bounds: drag_bounds,
                    max_scroll,
                    thumb_w,
                    grab: grab_drag,
                },
                |_, _, _, cx| cx.new(|_| EmptyView),
            );
        let track = div()
            .id("hscroll-track")
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(10.))
            .mx(px(4.))
            .my(px(2.))
            .rounded(px(5.))
            .bg(rgb(p.bg_input))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let bounds = click_bounds.get();
                    let left = f32::from(bounds.origin.x);
                    let width = f32::from(bounds.size.width).max(1.0);
                    let travel = (width - thumb_w).max(0.0);
                    if travel <= 0.0 || max_scroll <= 0.0 {
                        return;
                    }
                    let x = f32::from(event.position.x) - left - thumb_w / 2.0;
                    let ratio = (x / travel).clamp(0.0, 1.0);
                    let target = ratio * max_scroll;
                    let _ = this.app.update(cx, |app, cx| app.set_h_scroll(target, cx));
                }),
            )
            .child(bounds_probe(probe_bounds))
            .child(thumb);
        div()
            .flex()
            .items_center()
            .w(px(list_w))
            .h(px(HSCROLLBAR_H))
            .flex_none()
            .child(track)
    }

    #[allow(clippy::too_many_arguments)]
    fn header_cell(
        &self,
        app: &FileManagerApp,
        label: &'static str,
        key: Option<SortKey>,
        column: ColumnId,
        width: f32,
        right: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = app.palette;
        let tab = app.tab();
        let active = key.is_some_and(|key| !tab.searching && tab.sort_key == key);
        let mut el = div()
            .id(SharedString::from(format!("hdr-{label}")))
            .relative()
            .flex()
            .items_center()
            .gap(px(4.))
            .h_full()
            .w(px(width))
            .flex_none()
            .px(px(6.));
        if let Some(key) = key {
            el = el
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.bg_row_hover)))
                .active(|s| s.bg(rgb(p.bg_button_pressed)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.app.update(cx, |app, cx| app.sort_by(key, cx));
                    }),
                );
        }
        if right {
            el = el.justify_end();
        }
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
        el = el.child(div().truncate().child(label));
        let separator = div()
            .id(SharedString::from(format!("hdr-resize-{label}")))
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(7.))
            .flex()
            .items_center()
            .justify_end()
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|s| s.bg(rgb(p.border_strong)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        let _ = this.app.update(cx, |app, cx| {
                            let width = auto_fit_column_width(app, column);
                            app.column_widths.set(column, width);
                            cx.notify();
                        });
                    } else {
                        let x = f32::from(event.position.x);
                        let _ = this.app.update(cx, |app, _| {
                            app.begin_column_resize(column, width, x);
                        });
                    }
                }),
            )
            .on_drag(ColumnDrag, |_, _, _, cx| cx.new(|_| EmptyView))
            .child(div().w(px(1.)).h(px(16.)).bg(rgb(p.border_subtle)));
        el.child(separator)
    }
}

impl Render for FileList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        let app = app_entity.read(cx);
        let p = app.palette;
        let view_mode = app.tab().view_mode;
        let (len, loading, error, empty, empty_text, list_state, columns, cell_h, width) = {
            let tab = app.tab();
            let len = tab.visible.len();
            let loading = tab.loading || tab.search_loading;
            let error = tab.error.clone();
            let empty = len == 0 && !loading && error.is_none();
            let empty_text = if !tab.filter.is_empty() {
                "No hay resultados."
            } else if tab.path.starts_with(places::trash_dir()) {
                "La Papelera de reciclaje está vacía."
            } else {
                "Esta carpeta está vacía."
            };
            let width = list_viewport_width(app, window);
            let columns = app.columns_for(view_mode, width).max(1);
            let (_, cell_h) = app.cell_size_for(view_mode);
            (
                len,
                loading,
                error,
                empty,
                empty_text,
                tab.list.clone(),
                columns,
                cell_h,
                width,
            )
        };
        let row_h = cell_h;
        let total_rows = if view_mode.is_icons() {
            len.div_ceil(columns)
        } else {
            len
        };
        let key = (total_rows, row_h.to_bits());
        let previous_key = app.tab().list_key.get();
        if previous_key != Some(key) {
            let previous_offset =
                (-f32::from(app.tab().list.scroll_px_offset_for_scrollbar().y)).max(0.0);
            let old_row_h = previous_key
                .map(|(_, bits)| f32::from_bits(bits))
                .unwrap_or(row_h);
            list_state.reset_with_uniform_height(total_rows, px(row_h));
            app.tab().list_key.set(Some(key));
            if previous_offset > 0.0
                && old_row_h > 0.0
                && app.tab().restore_scroll.get().is_none()
                && app.tab().pending_reveal.get().is_none()
            {
                let top_row = (previous_offset / old_row_h).floor();
                app.tab()
                    .restore_scroll
                    .set(Some((top_row * row_h).max(0.0)));
            }
        }
        if let Some(offset) = app.tab().restore_scroll.take() {
            let offset = offset.max(0.0);
            list_state.set_offset_from_scrollbar(point(px(0.), px(-offset)));
        }
        if let Some(ix) = app.tab().pending_reveal.take() {
            let row = if view_mode.is_icons() {
                ix / columns
            } else {
                ix
            };
            list_state.scroll_to_reveal_item(row);
        }
        {
            let epoch = self.hover_epoch.clone();
            list_state.set_scroll_handler(move |_event, _window, _cx| {
                epoch.set(epoch.get().wrapping_add(1));
            });
        }
        let header = if view_mode == ViewMode::Details {
            Some(self.render_list_header(app, width, cx))
        } else {
            None
        };
        let hbar = if view_mode == ViewMode::Details {
            let cols = effective_columns(app, width);
            if cols.total > width + 0.5 {
                Some(self.render_hscrollbar(app, width, &cols, cx))
            } else {
                None
            }
        } else {
            None
        };
        let app_weak = self.app.clone();
        let rows = self.rows.clone();
        let hover_epoch = self.hover_epoch.clone();
        let marquee = app.marquee.clone();
        let marquee_overlay = keyed_view(window, cx, "marquee-overlay", || {
            MarqueeOverlay::new(app_weak.clone(), marquee.clone())
        });
        let list_view = keyed_view(window, cx, "list-view", || {
            ListView::new(
                app_weak.clone(),
                rows.clone(),
                hover_epoch.clone(),
                marquee_overlay.clone(),
            )
        });
        let list_view_weak = list_view.downgrade();
        let scrollbar_view = keyed_view(window, cx, "scrollbar-view", || {
            ScrollbarView::new(
                app_weak.clone(),
                list_view_weak.clone(),
                hover_epoch.clone(),
            )
        });
        let list_row = div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(list_view)
            .child(scrollbar_view);
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(list_row)
            .when_some(hbar, |el, hbar| el.child(hbar))
            .when(loading && len == 0, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgb(p.bg_content))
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
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(p.bg_content))
            .when_some(header, |el, header| el.child(header))
            .child(body)
            .into_any_element()
    }
}

struct ListView {
    app: WeakEntity<FileManagerApp>,
    rows: Rc<RefCell<HashMap<usize, Entity<RowView>>>>,
    hover_epoch: Rc<Cell<u64>>,
    marquee_overlay: Entity<MarqueeOverlay>,
}

impl ListView {
    fn new(
        app: WeakEntity<FileManagerApp>,
        rows: Rc<RefCell<HashMap<usize, Entity<RowView>>>>,
        hover_epoch: Rc<Cell<u64>>,
        marquee_overlay: Entity<MarqueeOverlay>,
    ) -> Self {
        Self {
            app,
            rows,
            hover_epoch,
            marquee_overlay,
        }
    }
}

struct MarqueeOverlay {
    app: WeakEntity<FileManagerApp>,
    marquee: Rc<RefCell<Option<MarqueeState>>>,
    auto_scroll: Rc<Cell<bool>>,
}

impl MarqueeOverlay {
    fn new(app: WeakEntity<FileManagerApp>, marquee: Rc<RefCell<Option<MarqueeState>>>) -> Self {
        Self {
            app,
            marquee,
            auto_scroll: Rc::new(Cell::new(false)),
        }
    }
}

impl Render for MarqueeOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let palette = app_entity.read(cx).palette;
        let overlay_id = cx.entity_id();
        let paint_marquee = self.marquee.clone();
        let move_marquee = self.marquee.clone();
        let move_app = self.app.clone();
        let move_auto = self.auto_scroll.clone();
        let up_marquee = self.marquee.clone();
        let up_app = self.app.clone();
        let up_auto = self.auto_scroll.clone();
        let pending_app = self.app.clone();
        let pending_marquee = self.marquee.clone();
        let overlay = canvas(
            |_, _, _| (),
            move |bounds, _, window, _cx| {
                {
                    let guard = paint_marquee.borrow();
                    if let Some(state) = guard.as_ref()
                        && state.moved
                        && let Some(marquee_rect) = state.paint_rect
                    {
                        let left = f32::from(bounds.left());
                        let top = f32::from(bounds.top());
                        let right = f32::from(bounds.right());
                        let bottom = f32::from(bounds.bottom());
                        let x0 = marquee_rect.left.clamp(left, right);
                        let x1 = marquee_rect.right.clamp(left, right);
                        let y0 = marquee_rect.top.clamp(top, bottom);
                        let y1 = marquee_rect.bottom.clamp(top, bottom);
                        if x1 > x0 && y1 > y0 {
                            let rect =
                                Bounds::new(point(px(x0), px(y0)), size(px(x1 - x0), px(y1 - y0)));
                            window.paint_quad(fill(rect, rgba((palette.accent << 8) | 0x44)));
                            window.paint_quad(outline(
                                rect,
                                rgb(palette.accent),
                                BorderStyle::Solid,
                            ));
                        }
                    }
                }
                let marquee_move = move_marquee.clone();
                let app_move = move_app.clone();
                let auto_move = move_auto.clone();
                window.on_captured_mouse_event(
                    move |event: &MouseMoveEvent, phase, _window, cx| {
                        if phase != DispatchPhase::Capture || marquee_move.borrow().is_none() {
                            return;
                        }
                        let x = f32::from(event.position.x);
                        let y = f32::from(event.position.y);
                        let scroll = app_move
                            .update(cx, |app, cx| app.update_marquee(x, y, cx))
                            .ok()
                            .flatten();
                        cx.notify(overlay_id);
                        if scroll.is_some() && !auto_move.get() {
                            auto_move.set(true);
                            let auto_loop = auto_move.clone();
                            let marquee_loop = marquee_move.clone();
                            let app_loop = app_move.clone();
                            cx.spawn(async move |cx: &mut AsyncApp| {
                                loop {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(16))
                                        .await;
                                    if !auto_loop.get() || marquee_loop.borrow().is_none() {
                                        auto_loop.set(false);
                                        break;
                                    }
                                    let cont = cx.update(|cx| {
                                        let cont = app_loop
                                            .update(cx, |app, cx| app.auto_scroll_marquee(cx))
                                            .unwrap_or(false);
                                        cx.notify(overlay_id);
                                        cont
                                    });
                                    if !cont {
                                        auto_loop.set(false);
                                        break;
                                    }
                                }
                            })
                            .detach();
                        }
                    },
                );
                let marquee_up = up_marquee.clone();
                let app_up = up_app.clone();
                let auto_up = up_auto.clone();
                window.on_captured_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || event.button != MouseButton::Left
                        || marquee_up.borrow().is_none()
                    {
                        return;
                    }
                    auto_up.set(false);
                    let x = f32::from(event.position.x);
                    let y = f32::from(event.position.y);
                    let _ = app_up.update(cx, |app, cx| app.finish_marquee(x, y, cx));
                    window.release_mouse_events();
                    cx.notify(overlay_id);
                });
                let app_pending = pending_app.clone();
                let marquee_pending = pending_marquee.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                        return;
                    }
                    if marquee_pending.borrow().is_some() {
                        return;
                    }
                    let has_drag = cx.has_active_drag();
                    let _ = app_pending.update(cx, |app, cx| {
                        if has_drag {
                            app.clear_pending_click();
                        } else {
                            app.finish_pending_click(cx);
                        }
                    });
                });
            },
        );
        div()
            .relative()
            .size_full()
            .child(overlay.absolute().top_0().left_0().size_full())
            .into_any_element()
    }
}

impl Render for ListView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let (list_state, view_mode, columns, cell_h) = {
            let app = app_entity.read(cx);
            let tab = app.tab();
            let view_mode = tab.view_mode;
            let width = list_viewport_width(app, window);
            let columns = app.columns_for(view_mode, width).max(1);
            let (_, cell_h) = app.cell_size_for(view_mode);
            (tab.list.clone(), view_mode, columns, cell_h)
        };
        let app = self.app.clone();
        let rows = self.rows.clone();
        let hover_epoch = self.hover_epoch.clone();
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let _ = this.app.update(cx, |app, cx| {
                        app.cancel_path_edit(cx);
                        app.blur_search(cx);
                        app.click_empty(event, cx);
                        app.begin_marquee(event);
                    });
                    window.capture_mouse_events();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let _ = this.app.update(cx, |app, cx| {
                        app.cancel_path_edit(cx);
                        app.blur_search(cx);
                        app.click_empty(event, cx);
                    });
                }),
            )
            .child(
                list(list_state, move |row_ix, _window, cx| {
                    let Some(app_entity) = app.upgrade() else {
                        return div().into_any_element();
                    };
                    let len = app_entity.read(cx).tab().visible.len();
                    if view_mode.is_icons() {
                        let start = row_ix * columns;
                        let end = (start + columns).min(len);
                        let mut cells: Vec<AnyElement> =
                            Vec::with_capacity(end.saturating_sub(start));
                        for ix in start..end {
                            cells.push(
                                row_view(&rows, &app, &hover_epoch, cx, ix).into_any_element(),
                            );
                        }
                        div()
                            .flex()
                            .flex_none()
                            .h(px(cell_h))
                            .w_full()
                            .children(cells)
                            .into_any_element()
                    } else {
                        row_view(&rows, &app, &hover_epoch, cx, row_ix).into_any_element()
                    }
                })
                .flex_1()
                .min_w_0()
                .min_h_0(),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(self.marquee_overlay.clone()),
            )
            .into_any_element()
    }
}

struct ScrollbarDragState {
    grab_offset: f32,
    last_notify: Instant,
    pending: bool,
}

struct ScrollbarView {
    app: WeakEntity<FileManagerApp>,
    list_view: WeakEntity<ListView>,
    hover_epoch: Rc<Cell<u64>>,
    drag: Rc<RefCell<Option<ScrollbarDragState>>>,
    last_thumbs: Vec<PathBuf>,
    last_offset: Cell<f32>,
}

impl ScrollbarView {
    fn new(
        app: WeakEntity<FileManagerApp>,
        list_view: WeakEntity<ListView>,
        hover_epoch: Rc<Cell<u64>>,
    ) -> Self {
        Self {
            app,
            list_view,
            hover_epoch,
            drag: Rc::new(RefCell::new(None)),
            last_thumbs: Vec::new(),
            last_offset: Cell::new(0.0),
        }
    }
}

impl Render for ScrollbarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let (
            p,
            list_state,
            viewport_h,
            list_top,
            offset,
            max_offset,
            view_mode,
            columns,
            row_h,
            total_rows,
            len,
        ) = {
            let app = app_entity.read(cx);
            let p = app.palette;
            let tab = app.tab();
            let list_state = tab.list.clone();
            let view_mode = tab.view_mode;
            let width = list_viewport_width(app, window);
            let columns = app.columns_for(view_mode, width).max(1);
            let row_h = app.cell_size_for(view_mode).1;
            let len = tab.visible.len();
            let total_rows = if view_mode.is_icons() {
                len.div_ceil(columns)
            } else {
                len
            };
            let header = if view_mode == ViewMode::Details {
                LIST_HEADER_H
            } else {
                0.0
            };
            let measured_h = f32::from(list_state.viewport_bounds().size.height);
            let hbar = if view_mode == ViewMode::Details
                && effective_columns(app, width).total > width + 0.5
            {
                HSCROLLBAR_H
            } else {
                0.0
            };
            let viewport_h = if measured_h > 0.0 {
                measured_h
            } else {
                (f32::from(window.viewport_size().height) - CHROME_H - header - hbar).max(32.0)
            };
            let list_top = TITLEBAR_H + ADDRESSBAR_H + header;
            let offset = -f32::from(list_state.scroll_px_offset_for_scrollbar().y);
            let max_offset = if f32::from(list_state.viewport_bounds().size.height) > 0.0 {
                f32::from(list_state.max_offset_for_scrollbar().y)
            } else {
                (total_rows as f32 * row_h - viewport_h).max(0.0)
            };
            (
                p, list_state, viewport_h, list_top, offset, max_offset, view_mode, columns, row_h,
                total_rows, len,
            )
        };
        if (offset - self.last_offset.get()).abs() > 0.5 {
            self.last_offset.set(offset);
            self.hover_epoch.set(self.hover_epoch.get().wrapping_add(1));
        }
        let mut thumbs_changed = false;
        {
            let app = app_entity.read(cx);
            let tab = app.tab();
            if app.settings.previews && len > 0 {
                let first_row =
                    ((offset / row_h).floor() as usize).min(total_rows.saturating_sub(1));
                let visible_rows = (viewport_h / row_h).ceil() as usize + 2;
                let end_row = (first_row + visible_rows).min(total_rows);
                let (start_ix, end_ix) = if view_mode.is_icons() {
                    ((first_row * columns).min(len), (end_row * columns).min(len))
                } else {
                    (first_row.min(len), end_row.min(len))
                };
                let mut seen = 0usize;
                for ix in start_ix..end_ix {
                    let entry = &tab.entries[tab.visible[ix]];
                    if thumbs::is_previewable(&entry.path) {
                        if self
                            .last_thumbs
                            .get(seen)
                            .is_none_or(|path| path != &entry.path)
                        {
                            thumbs_changed = true;
                            break;
                        }
                        seen += 1;
                    }
                }
                if !thumbs_changed && seen != self.last_thumbs.len() {
                    thumbs_changed = true;
                }
                if thumbs_changed {
                    let mut paths = Vec::with_capacity(end_ix.saturating_sub(start_ix));
                    for ix in start_ix..end_ix {
                        let entry = &tab.entries[tab.visible[ix]];
                        if thumbs::is_previewable(&entry.path) {
                            paths.push(entry.path.clone());
                        }
                    }
                    self.last_thumbs = paths;
                }
            } else if !self.last_thumbs.is_empty() {
                self.last_thumbs.clear();
                thumbs_changed = true;
            }
        }
        if thumbs_changed {
            let paths = std::mem::take(&mut self.last_thumbs);
            let _ = self
                .app
                .update(cx, |app, cx| app.request_thumbs(&paths, cx));
            self.last_thumbs = paths;
        }
        let content_h = max_offset + viewport_h;
        let show_scrollbar = max_offset > 1.0;
        let track_top = list_top + 2.0;
        let track_h = (viewport_h - 4.0).max(1.0);
        let thumb_h = if content_h > 0.0 {
            (viewport_h * viewport_h / content_h).max(30.0).min(track_h)
        } else {
            0.0
        };
        let travel = (track_h - thumb_h).max(0.0);
        let thumb_top = if max_offset > 0.0 && travel > 0.0 {
            (offset / max_offset).clamp(0.0, 1.0) * travel
        } else {
            0.0
        };
        let drag = self.drag.clone();
        let sb_id = cx.entity_id();
        let lv_id = self.list_view.entity_id();
        let list_for_canvas = list_state.clone();
        let canvas_el = canvas(
            |_, _, _| (),
            move |bounds, _, window, _cx| {
                let left = f32::from(bounds.left()) + 3.0;
                let right = f32::from(bounds.right()) - 3.0;
                let list = list_for_canvas.clone();
                let drag_down = drag.clone();
                let drag_move = drag.clone();
                let drag_up = drag.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !show_scrollbar
                    {
                        return;
                    }
                    let x = f32::from(event.position.x);
                    let y = f32::from(event.position.y);
                    if x < left || x > right || y < track_top || y > track_top + track_h {
                        return;
                    }
                    let thumb_top_window = track_top + thumb_top;
                    if y >= thumb_top_window && y <= thumb_top_window + thumb_h {
                        *drag_down.borrow_mut() = Some(ScrollbarDragState {
                            grab_offset: y - thumb_top_window,
                            last_notify: Instant::now() - Duration::from_millis(16),
                            pending: false,
                        });
                        list.scrollbar_drag_started();
                        window.capture_mouse_events();
                    } else if travel > 0.0 && max_offset > 0.0 {
                        let ratio = (((y - track_top) - thumb_h / 2.0) / travel).clamp(0.0, 1.0);
                        let target = ratio * max_offset;
                        list.set_offset_from_scrollbar(point(px(0.), px(-target)));
                    } else {
                        return;
                    }
                    cx.notify(sb_id);
                    cx.notify(lv_id);
                    cx.stop_propagation();
                });
                let list = list_for_canvas.clone();
                window.on_captured_mouse_event(
                    move |event: &MouseMoveEvent, phase, _window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let Some(grab_offset) =
                            drag_move.borrow().as_ref().map(|state| state.grab_offset)
                        else {
                            return;
                        };
                        if travel <= 0.0 || max_offset <= 0.0 {
                            return;
                        }
                        let y = f32::from(event.position.y);
                        let ratio = ((y - grab_offset - track_top) / travel).clamp(0.0, 1.0);
                        let target = ratio * max_offset;
                        list.set_offset_from_scrollbar(point(px(0.), px(-target)));
                        let now = Instant::now();
                        let should_notify = {
                            let mut state = drag_move.borrow_mut();
                            let Some(drag) = state.as_mut() else {
                                return;
                            };
                            if now.duration_since(drag.last_notify) >= Duration::from_millis(16) {
                                drag.last_notify = now;
                                drag.pending = false;
                                true
                            } else {
                                let schedule = !drag.pending;
                                drag.pending = true;
                                if schedule {
                                    let drag = drag_move.clone();
                                    cx.spawn(async move |cx: &mut AsyncApp| {
                                        cx.background_executor()
                                            .timer(Duration::from_millis(16))
                                            .await;
                                        cx.update(|cx| {
                                            let mut state = drag.borrow_mut();
                                            let Some(drag) = state.as_mut() else {
                                                return;
                                            };
                                            if !drag.pending {
                                                return;
                                            }
                                            drag.pending = false;
                                            drag.last_notify = Instant::now();
                                            drop(state);
                                            cx.notify(sb_id);
                                            cx.notify(lv_id);
                                        });
                                    })
                                    .detach();
                                }
                                false
                            }
                        };
                        if should_notify {
                            cx.notify(sb_id);
                            cx.notify(lv_id);
                        }
                    },
                );
                let list = list_for_canvas.clone();
                window.on_captured_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    if drag_up.borrow_mut().take().is_none() {
                        return;
                    }
                    window.release_mouse_events();
                    list.scrollbar_drag_ended();
                    cx.notify(sb_id);
                    cx.notify(lv_id);
                });
            },
        );
        div()
            .relative()
            .w(px(SCROLLBAR_GUTTER))
            .flex_none()
            .h_full()
            .child(
                div()
                    .id("list-scrollbar-track")
                    .absolute()
                    .top(px(2.))
                    .bottom(px(2.))
                    .left(px(3.))
                    .right(px(3.))
                    .rounded(px(4.))
                    .when(show_scrollbar, |el| {
                        el.child(
                            div()
                                .id("list-scrollbar-thumb")
                                .absolute()
                                .left_0()
                                .w_full()
                                .top(px(thumb_top))
                                .h(px(thumb_h))
                                .rounded(px(4.))
                                .bg(rgb(p.scrollbar))
                                .hover(|s| s.bg(rgb(p.scrollbar_hover))),
                        )
                    }),
            )
            .child(canvas_el.absolute().top_0().left_0().size_full())
            .into_any_element()
    }
}

const CRUMB_CHAR_W: f32 = 7.2;
const CRUMB_PAD_W: f32 = 16.0;
const CRUMB_ICON_W: f32 = 22.0;
const CRUMB_CHEVRON_W: f32 = 12.0;

fn crumb_estimated_width(label: &str, has_icon: bool) -> f32 {
    CRUMB_PAD_W
        + if has_icon { CRUMB_ICON_W } else { 0.0 }
        + label.chars().count() as f32 * CRUMB_CHAR_W
}

fn crumbs_total_width(widths: &[f32]) -> f32 {
    widths.iter().sum::<f32>() + CRUMB_CHEVRON_W * widths.len().saturating_sub(1) as f32
}

#[derive(Debug, PartialEq)]
struct BreadcrumbPlan {
    visible: Vec<Option<usize>>,
    hidden: Vec<usize>,
}

fn plan_breadcrumbs(widths: &[f32], avail: f32) -> BreadcrumbPlan {
    let n = widths.len();
    if n == 0 {
        return BreadcrumbPlan {
            visible: Vec::new(),
            hidden: Vec::new(),
        };
    }
    if n <= 2 || crumbs_total_width(widths) <= avail {
        return BreadcrumbPlan {
            visible: (0..n).map(Some).collect(),
            hidden: Vec::new(),
        };
    }
    let ellipsis_w = crumb_estimated_width("…", false);
    let first = 0;
    let last = n - 1;
    let mut kept: Vec<usize> = Vec::new();
    let fits = |kept: &[usize]| -> bool {
        let mut ws = vec![widths[first], ellipsis_w];
        ws.extend(kept.iter().map(|&i| widths[i]));
        ws.push(widths[last]);
        crumbs_total_width(&ws) <= avail
    };
    if fits(&kept) {
        for i in (1..n - 1).rev() {
            let mut candidate = Vec::with_capacity(kept.len() + 1);
            candidate.push(i);
            candidate.extend_from_slice(&kept);
            if fits(&candidate) {
                kept = candidate;
            } else {
                break;
            }
        }
    }
    let hidden: Vec<usize> = (1..n - 1).filter(|i| !kept.contains(i)).collect();
    let mut visible = vec![Some(first), None];
    visible.extend(kept.into_iter().map(Some));
    visible.push(Some(last));
    BreadcrumbPlan { visible, hidden }
}

fn truncate_crumb_label(label: &str, max_width: f32, has_icon: bool) -> String {
    let fixed = CRUMB_PAD_W + if has_icon { CRUMB_ICON_W } else { 0.0 };
    let max_chars = ((max_width - fixed) / CRUMB_CHAR_W).floor() as isize;
    let chars: Vec<char> = label.chars().collect();
    if max_chars < 1 || chars.len() as isize <= max_chars {
        return label.to_string();
    }
    let keep = (max_chars as usize).saturating_sub(1).max(1);
    let mut out: String = chars.into_iter().take(keep).collect();
    out.push('…');
    out
}

impl FileManagerApp {
    fn render_icon_cell(
        &self,
        visible_ix: usize,
        cell: (f32, f32),
        cx: &AppCx,
        paint: RowPaint,
    ) -> Stateful<Div> {
        let RowPaint {
            focused,
            hovered,
            app,
            cache,
        } = paint;
        let (cell_w, cell_h) = cell;
        let p = self.palette;
        let tab = self.tab();
        let Some(&entry_ix) = tab.visible.get(visible_ix) else {
            return div().id(("icon-cell", visible_ix));
        };
        let entry = &tab.entries[entry_ix];
        let selected = is_selected(&tab.selected, &entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let cut = self.is_cut(&entry.path);
        let expected_name = entry_name(entry, tab.show_extensions);
        if cache.name.as_str() != expected_name {
            cache.name = SharedString::from(expected_name);
        }
        let name = cache.name.clone();
        let inner_w = (cell_w - ICON_CELL_GAP_X).max(0.0);
        let inner_h = (cell_h - ICON_CELL_GAP_Y).max(0.0);
        let rename_field_h = if renaming {
            let content_width = ((inner_w - 2.0) - 2.0 * RENAME_ICON_PAD_X - 2.0).max(24.0);
            self.rename
                .as_ref()
                .map(|rename| {
                    let lines = rename_layout(&rename.text, content_width, rename.text_size);
                    let visible = lines.len().clamp(1, RENAME_ICON_MAX_LINES) as f32;
                    visible * RENAME_ICON_LINE_HEIGHT + 2.0 * RENAME_ICON_PAD_Y + 2.0
                })
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let glyph = self.icon_size_for(tab.view_mode);
        let glyph = if renaming {
            icon_glyph_with_rename(glyph, inner_h, rename_field_h)
        } else {
            glyph
        };
        let icon_element = file_thumb(entry, glyph, &self.thumbs, self.settings.previews)
            .unwrap_or_else(|| file_icon_sized(entry, p, glyph, app));
        let sel_bg = if focused {
            p.bg_selected
        } else {
            p.bg_selected_inactive
        };
        let el = div()
            .id(("icon-cell", visible_ix))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .w(px(inner_w))
            .h(px(inner_h))
            .mx(px(ICON_CELL_GAP_X / 2.0))
            .my(px(ICON_CELL_GAP_Y / 2.0))
            .flex_none()
            .py(px(1.))
            .rounded(px(6.))
            .border_1()
            .border_color(if selected {
                rgb(if focused {
                    p.border_selected
                } else {
                    p.border_subtle
                })
            } else {
                rgba(0x00000000)
            })
            .when(selected, |el| el.bg(rgb(sel_bg)))
            .when(!selected && hovered, |el| el.bg(rgb(p.bg_row_hover)))
            .when(cut, |el| el.opacity(0.5))
            .on_any_mouse_down(cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                if !matches!(
                    event.button,
                    MouseButton::Left | MouseButton::Right | MouseButton::Middle
                ) {
                    return;
                }
                app.click_row(visible_ix, event, cx);
            }))
            .child(icon_element)
            .when(renaming, |el| {
                el.child(rename_box(
                    self.rename.as_ref().unwrap(),
                    p,
                    (inner_w - 2.0).max(24.0),
                    true,
                    cx,
                ))
            })
            .when(!renaming, |el| {
                el.child(
                    div()
                        .w_full()
                        .text_center()
                        .text_xs()
                        .line_height(px(16.))
                        .text_ellipsis()
                        .line_clamp(2)
                        .child(name),
                )
            });
        let in_trash = entry.path.starts_with(places::trash_dir());
        let el = if renaming || in_trash {
            el
        } else {
            attach_drag_source(el, entry, cx)
        };
        if entry.is_dir() && !in_trash {
            attach_drop_target(el, p, DropTarget::Folder(entry.path.clone()))
        } else {
            el
        }
    }

    fn render_list_row(
        &self,
        visible_ix: usize,
        list_w: f32,
        cx: &AppCx,
        paint: RowPaint,
    ) -> Stateful<Div> {
        let RowPaint {
            focused,
            hovered,
            app,
            cache,
        } = paint;
        let p = self.palette;
        let tab = self.tab();
        let Some(&entry_ix) = tab.visible.get(visible_ix) else {
            return div().id(("list-row", visible_ix));
        };
        let entry = &tab.entries[entry_ix];
        let selected = is_selected(&tab.selected, &entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let rename_width = list_w - COL_SIZE_W - if tab.searching { 230.0 } else { 42.0 };
        let cut = self.is_cut(&entry.path);
        let expected_name = entry_name(entry, tab.show_extensions);
        if cache.name.as_str() != expected_name {
            cache.name = SharedString::from(expected_name);
        }
        let name = cache.name.clone();
        let size = if entry.is_dir() {
            SharedString::default()
        } else {
            if cache.size_key != Some(entry.size) {
                cache.size_key = Some(entry.size);
                cache.size = format_size_es_shared(entry.size);
            }
            cache.size.clone()
        };
        let location = if tab.searching {
            SharedString::from(display_location(&entry.location))
        } else {
            SharedString::default()
        };
        let icon_element = file_thumb(entry, 18., &self.thumbs, self.settings.previews)
            .unwrap_or_else(|| file_icon_element(entry, p, app));
        let sel_bg = if focused {
            p.bg_selected
        } else {
            p.bg_selected_inactive
        };
        let row_h = self.cell_size_for(tab.view_mode).1;
        let el = div()
            .id(("list-row", visible_ix))
            .relative()
            .flex()
            .items_center()
            .h(px(row_h))
            .w_full()
            .flex_none()
            .when(!selected && hovered, |el| el.bg(rgb(p.bg_row_hover)))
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
            .on_any_mouse_down(cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                if !matches!(
                    event.button,
                    MouseButton::Left | MouseButton::Right | MouseButton::Middle
                ) {
                    return;
                }
                app.click_row(visible_ix, event, cx);
            }))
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
                        el.child(rename_box(
                            self.rename.as_ref().unwrap(),
                            p,
                            rename_width,
                            false,
                            cx,
                        ))
                    })
                    .when(!renaming, |el| {
                        el.child(div().flex_1().min_w_0().truncate().text_sm().child(name))
                    })
                    .when(!location.is_empty(), |el| {
                        el.child(
                            div()
                                .id(("list-row-location", visible_ix))
                                .w(px(180.))
                                .flex_none()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .tooltip(tooltip(location.clone(), p))
                                .child(location.clone()),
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
            );
        let in_trash = entry.path.starts_with(places::trash_dir());
        let el = if renaming || in_trash {
            el
        } else {
            attach_drag_source(el, entry, cx)
        };
        if entry.is_dir() && !in_trash {
            attach_drop_target(el, p, DropTarget::Folder(entry.path.clone()))
        } else {
            el
        }
    }

    fn render_row(
        &self,
        visible_ix: usize,
        list_w: f32,
        cx: &AppCx,
        paint: RowPaint,
    ) -> Stateful<Div> {
        let RowPaint {
            focused,
            hovered,
            app,
            cache,
        } = paint;
        let p = self.palette;
        let tab = self.tab();
        let Some(&entry_ix) = tab.visible.get(visible_ix) else {
            return div().id(("row", visible_ix));
        };
        let entry = &tab.entries[entry_ix];
        let selected = is_selected(&tab.selected, &entry.path);
        let renaming = self.rename.as_ref().is_some_and(|r| r.path == entry.path);
        let cut = self.is_cut(&entry.path);
        let searching = tab.searching;
        let cols = effective_columns(self, list_w);
        let rename_width = cols.name - 42.0;
        let expected_name = entry_name(entry, tab.show_extensions);
        if cache.name.as_str() != expected_name {
            cache.name = SharedString::from(expected_name);
        }
        let name = cache.name.clone();
        let modified = match entry.modified {
            None => SharedString::default(),
            Some(time) => {
                if cache.modified_key != Some(time) {
                    cache.modified_key = Some(time);
                    cache.modified = format_date_shared(time);
                }
                cache.modified.clone()
            }
        };
        let type_label = SharedString::from(file_kind::describe_entry_details_quick(entry));
        let size = if entry.is_dir() {
            SharedString::default()
        } else {
            if cache.size_key != Some(entry.size) {
                cache.size_key = Some(entry.size);
                cache.size = format_size_es_shared(entry.size);
            }
            cache.size.clone()
        };
        let location = if searching {
            SharedString::from(display_location(&entry.location))
        } else {
            SharedString::default()
        };
        let icon_element = file_thumb(entry, 18., &self.thumbs, self.settings.previews)
            .unwrap_or_else(|| file_icon_element(entry, p, app));
        let sel_bg = if focused {
            p.bg_selected
        } else {
            p.bg_selected_inactive
        };
        let row_h = self.cell_size_for(tab.view_mode).1;
        let el = div()
            .id(("row", visible_ix))
            .relative()
            .flex()
            .items_center()
            .h(px(row_h))
            .w_full()
            .flex_none()
            .overflow_hidden()
            .when(!selected && hovered, |el| el.bg(rgb(p.bg_row_hover)))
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
            .on_any_mouse_down(cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                if !matches!(
                    event.button,
                    MouseButton::Left | MouseButton::Right | MouseButton::Middle
                ) {
                    return;
                }
                app.click_row(visible_ix, event, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h_full()
                    .flex_none()
                    .w(px(cols.total))
                    .ml(px(-cols.h_scroll))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_none()
                            .w(px(cols.name))
                            .min_w_0()
                            .h_full()
                            .pl(px(8.))
                            .pr(px(8.))
                            .child(icon_element)
                            .when(renaming, |el| {
                                el.child(rename_box(
                                    self.rename.as_ref().unwrap(),
                                    p,
                                    rename_width,
                                    false,
                                    cx,
                                ))
                            })
                            .when(!renaming, |el| {
                                el.child(div().flex_1().min_w_0().truncate().text_sm().child(name))
                            }),
                    )
                    .when(cols.show_location, |el| {
                        el.child(
                            div()
                                .id(("row-location", visible_ix))
                                .w(px(cols.location))
                                .flex_none()
                                .px(px(6.))
                                .truncate()
                                .text_color(rgb(p.text_secondary))
                                .tooltip(tooltip(location.clone(), p))
                                .child(location.clone()),
                        )
                    })
                    .child(
                        div()
                            .w(px(cols.modified))
                            .flex_none()
                            .px(px(6.))
                            .truncate()
                            .text_color(rgb(p.text_secondary))
                            .child(modified),
                    )
                    .child(
                        div()
                            .w(px(cols.kind))
                            .flex_none()
                            .px(px(6.))
                            .truncate()
                            .text_color(rgb(p.text_secondary))
                            .child(type_label),
                    )
                    .child(
                        div()
                            .w(px(cols.size))
                            .flex_none()
                            .px(px(6.))
                            .text_right()
                            .text_color(rgb(p.text_secondary))
                            .child(size),
                    ),
            );
        let in_trash = entry.path.starts_with(places::trash_dir());
        let el = if renaming || in_trash {
            el
        } else {
            attach_drag_source(el, entry, cx)
        };
        if entry.is_dir() && !in_trash {
            attach_drop_target(el, p, DropTarget::Folder(entry.path.clone()))
        } else {
            el
        }
    }

    fn render_titlebar(&self, window: &mut Window, cx: &AppCx) -> Div {
        let p = self.palette;
        let maximized = window.is_maximized();
        if let Some(picker) = self.picker.as_ref() {
            let title = picker.title();
            let title_area = div()
                .id("picker-titlebar")
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_1()
                .min_w_0()
                .h_full()
                .pl(px(12.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, event: &MouseDownEvent, window, _| {
                        if event.click_count >= 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    }),
                )
                .child(icon("folder", 16., p.icon))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                );
            return div()
                .flex()
                .items_center()
                .h(px(TITLEBAR_H))
                .flex_none()
                .bg(rgb(p.bg))
                .border_b_1()
                .border_color(rgb(p.bottom_border_line))
                .child(title_area)
                .child(self.render_window_controls(maximized, cx));
        }
        let win_w = f32::from(window.viewport_size().width);
        let strip_w = (win_w - CAPTION_W * 3.0 - TAB_SEARCH_W - TAB_SEARCH_MARGIN - 2.0).max(0.0);
        let n = self.tabs.len();
        let layout = tab_strip_layout(strip_w, n);
        self.tab_bounds.borrow_mut().clear();
        let panel_open = self.tab_panel.is_some();
        let search_button = div()
            .id("tab-search")
            .flex()
            .items_center()
            .justify_center()
            .w(px(TAB_SEARCH_W))
            .h(px(28.))
            .ml(px(4.))
            .mr(px(2.))
            .flex_none()
            .rounded(px(4.))
            .cursor_pointer()
            .tooltip(tooltip("Buscar pestañas (Ctrl+Mayús+A)", p))
            .when(panel_open, |el| el.bg(rgb(p.bg_tab_pressed)))
            .when(!panel_open, |el| {
                el.hover(|s| s.bg(rgb(p.bg_tab_hover)))
                    .active(|s| s.bg(rgb(p.bg_tab_pressed)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    cx.stop_propagation();
                    app.toggle_tab_panel(f32::from(window.viewport_size().height), cx);
                }),
            )
            .child(icon("chevron_down", 14., p.icon));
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
                    .id("tab-strip")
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
                                window.zoom_window();
                            } else {
                                window.start_window_move();
                            }
                        }),
                    )
                    .can_drop(|value, _, _| value.downcast_ref::<TabDrag>().is_some())
                    .on_drop(cx.listener(|app, drag: &TabDrag, _window, cx| {
                        app.drop_tab_drag(drag.from, cx);
                    }))
                    .children((0..n).map(|ix| {
                        let active = ix == self.active;
                        let width = if active {
                            layout.active_w
                        } else {
                            layout.inactive_w
                        };
                        let show_title = if active {
                            layout.show_active_title
                        } else {
                            layout.show_inactive_title
                        };
                        let gap_after = if ix + 1 < n { TAB_GAP } else { 0.0 };
                        self.render_tab(ix, &self.tabs[ix], width, show_title, gap_after, cx)
                    })),
            )
            .child(search_button)
            .child(self.render_window_controls(maximized, cx))
    }

    fn render_tab(
        &self,
        ix: usize,
        tab: &Tab,
        width: f32,
        show_title: bool,
        gap_after: f32,
        cx: &AppCx,
    ) -> Stateful<Div> {
        let p = self.palette;
        let active = ix == self.active;
        let title = tab_title(&tab.path);
        let is_home = tab.path == places::home_dir();
        let is_trash = tab.path.starts_with(places::trash_dir());
        let group = SharedString::from(format!("tab-{ix}"));
        let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_cell = cell.clone();
        let menu_cell = cell.clone();
        let bounds_map = self.tab_bounds.clone();
        let drop_target = self.tab_drag_target == Some(ix);
        let drag_title = title.clone();
        let icon_only = !active && !show_title;
        let padded = show_title;
        let tooltip_text = {
            let path_text = tab.path.display().to_string();
            if path_text == title {
                title.clone()
            } else {
                format!("{title} — {path_text}")
            }
        };
        let tab_icon = |size: f32| -> AnyElement {
            if is_home {
                icon("home", size, place_icon_color("home", p)).into_any_element()
            } else if is_trash {
                icon("delete", size, p.icon).into_any_element()
            } else {
                folder_icon_div_sized(p, size).into_any_element()
            }
        };
        let mut el = div()
            .id(("tab", ix))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .h(px(TAB_H))
            .w(px(width))
            .my(px(4.))
            .mr(px(gap_after))
            .flex_none()
            .overflow_hidden()
            .rounded(px(6.))
            .when(padded, |el| el.pl(px(8.)).pr(px(2.)).gap(px(6.)))
            .when(!padded, |el| el.justify_center().gap(px(4.)))
            .when(active, |el| el.bg(rgb(p.bg_tab_active)))
            .when(!active, |el| {
                el.hover(|s| s.bg(rgb(p.bg_tab_hover)))
                    .active(|s| s.bg(rgb(p.bg_tab_pressed)))
            })
            .when(drop_target, |el| {
                el.bg(rgb(p.bg_selected))
                    .border_1()
                    .border_color(rgb(p.accent))
            })
            .cursor_pointer()
            .tooltip(tooltip(tooltip_text, p))
            .child(
                canvas(
                    move |bounds, _, _| {
                        probe_cell.set(bounds);
                        bounds_map.borrow_mut().insert(ix, bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.select_tab(ix, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.select_tab(ix, cx);
                    app.open_tab_menu(anchor_from(&menu_cell, false), cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, window, cx| {
                    cx.stop_propagation();
                    app.close_tab(ix, window, cx);
                }),
            )
            .on_drag(TabDrag { from: ix }, move |_drag: &TabDrag, _, _, cx| {
                let drag_title = drag_title.clone();
                cx.new(|_| TabDragPreviewView {
                    title: SharedString::from(drag_title),
                    palette: p,
                })
            });
        if icon_only {
            let icon_el = tab_icon(width.clamp(4.0, 16.0));
            let show_hover_close = width >= 24.0;
            let mut icon_wrap = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.))
                .h(px(16.))
                .flex_none();
            if show_hover_close {
                icon_wrap = icon_wrap.child(
                    div()
                        .group_hover(group.clone(), |s| s.opacity(0.0))
                        .child(icon_el),
                );
                icon_wrap = icon_wrap.child(
                    div()
                        .id(("tab-close", ix))
                        .absolute()
                        .top(px(-4.))
                        .left(px(-4.))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .opacity(0.0)
                        .group_hover(group.clone(), |s| s.opacity(1.0))
                        .hover(|s| s.bg(rgb(p.bg_tab_close_hover)))
                        .active(|s| s.bg(rgb(p.bg_tab_pressed)))
                        .cursor_pointer()
                        .tooltip(tooltip("Cerrar la pestaña", p))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _, window, cx| {
                                cx.stop_propagation();
                                app.close_tab(ix, window, cx);
                            }),
                        )
                        .child(icon("dismiss", 12., p.icon_muted)),
                );
            } else {
                icon_wrap = icon_wrap.child(icon_el);
            }
            el = el.child(icon_wrap);
        } else {
            el = el.child(tab_icon(16.));
            if show_title {
                el = el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .text_color(rgb(if active { p.text } else { p.text_secondary }))
                        .child(title.clone()),
                );
            }
            let close = div()
                .id(("tab-close", ix))
                .flex()
                .items_center()
                .justify_center()
                .w(px(24.))
                .h(px(24.))
                .flex_none()
                .rounded(px(4.))
                .cursor_pointer()
                .tooltip(tooltip("Cerrar la pestaña", p))
                .hover(|s| s.bg(rgb(p.bg_tab_close_hover)))
                .active(|s| s.bg(rgb(p.bg_tab_pressed)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.close_tab(ix, window, cx);
                    }),
                )
                .child(icon("dismiss", 12., p.icon_muted));
            if active {
                el = el.child(close);
            } else {
                el = el.child(
                    close
                        .absolute()
                        .right(px(2.))
                        .top(px(3.))
                        .bg(rgb(p.bg_tab_hover))
                        .opacity(0.0)
                        .group_hover(group.clone(), |s| s.opacity(1.0)),
                );
            }
        }
        let drop_target = if is_trash {
            DropTarget::Trash
        } else {
            DropTarget::Folder(tab.path.clone())
        };
        attach_drop_target(el, p, drop_target)
    }

    fn render_window_controls(&self, maximized: bool, cx: &AppCx) -> Div {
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
                cx.listener(|app, _, window, cx| {
                    cx.stop_propagation();
                    if app.picker.is_some() {
                        app.cancel_picker_on_close(cx);
                    }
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

    fn render_addressbar(&self, window: &mut Window, cx: &AppCx) -> Div {
        let p = self.palette;
        let tab = self.tab();
        let can_back = tab.history_pos > 0;
        let can_fwd = tab.history_pos + 1 < tab.history.len();
        let can_up = tab.path.parent().is_some();
        let editing = self.path_edit.is_some();
        let search_w = (f32::from(window.viewport_size().width) * 0.22).clamp(180.0, 320.0);
        let crumbs_avail =
            (f32::from(window.viewport_size().width) - 216.0 - search_w - 18.0).max(100.0);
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
            .when(editing, |el| el.cursor_text())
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
                cx.listener(|app, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    app.path_edit_mouse_down(event, cx);
                }),
            )
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                app.path_edit_mouse_drag(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.path_edit_mouse_up(cx)),
            );
        if editing {
            let edit = self.path_edit.as_ref();
            let text = edit.map(|edit| edit.text.clone()).unwrap_or_default();
            let cursor = edit.map(|edit| edit.cursor).unwrap_or(0);
            let selection = edit.and_then(|edit| edit.selection);
            let measured = edit
                .map(|edit| f32::from(edit.text_bounds.get().size.width))
                .unwrap_or(0.0);
            let max_width = if measured > 0.0 {
                measured
            } else {
                (crumbs_avail - 24.0).max(24.0)
            };
            let (visible, cursor, selection, start_byte, end_byte) =
                rename_text_window(&text, cursor, selection, max_width);
            if let Some(edit) = edit {
                edit.view_start.set(start_byte);
                edit.view_end.set(end_byte);
            }
            let bounds = edit.map(|edit| edit.text_bounds.clone());
            let mut text_area = div()
                .relative()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .text_sm()
                .children(text_with_cursor(&visible, cursor, selection, p));
            if let Some(bounds) = bounds {
                text_area = text_area.child(
                    canvas(move |rect, _, _| bounds.set(rect), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                );
            }
            address = address.child(text_area);
        } else {
            address = address.child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .children(self.breadcrumbs(crumbs_avail, cx)),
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
                cx.listener(|app, _, _, cx| app.go_back(cx)),
            ))
            .child(nav_button(
                p,
                "nav-fwd",
                "arrow_right",
                "Adelante (Alt+Derecha)",
                can_fwd,
                cx.listener(|app, _, _, cx| app.go_forward(cx)),
            ))
            .child(nav_button(
                p,
                "nav-up",
                "arrow_up",
                "Subir (Alt+Arriba)",
                can_up,
                cx.listener(|app, _, _, cx| app.go_up(cx)),
            ))
            .child(nav_button(
                p,
                "nav-refresh",
                "arrow_clockwise",
                "Actualizar (F5)",
                true,
                cx.listener(|app, _, _, cx| app.reload_active(cx)),
            ))
            .child(address)
            .child(self.render_searchbox(search_w, cx))
    }

    fn breadcrumbs(&self, avail: f32, cx: &AppCx) -> Vec<AnyElement> {
        let p = self.palette;
        let path = &self.tab().path;
        let home = places::home_dir();
        let mut crumbs: Vec<(Option<&'static str>, String, PathBuf)> = Vec::new();
        if let Ok(rest) = path.strip_prefix(places::trash_dir()) {
            let trash = places::trash_dir();
            crumbs.push((
                Some("delete"),
                "Papelera de reciclaje".into(),
                trash.clone(),
            ));
            let mut acc = trash;
            for comp in rest.components() {
                acc.push(comp.as_os_str());
                crumbs.push((
                    None,
                    comp.as_os_str().to_string_lossy().into_owned(),
                    acc.clone(),
                ));
            }
        } else if let Ok(rest) = path.strip_prefix(&home) {
            crumbs.push((Some("home"), user_name(), home.clone()));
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
            crumbs.push((Some("hard_drive"), "Este equipo".into(), PathBuf::from("/")));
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
        let widths: Vec<f32> = crumbs
            .iter()
            .map(|(icon_name, label, _)| crumb_estimated_width(label, icon_name.is_some()))
            .collect();
        let plan = plan_breadcrumbs(&widths, avail);
        let last_ix = crumbs.len().saturating_sub(1);
        let visible_widths: Vec<f32> = plan
            .visible
            .iter()
            .map(|slot| match slot {
                Some(i) => widths[*i],
                None => crumb_estimated_width("…", false),
            })
            .collect();
        let overflow = crumbs_total_width(&visible_widths) - avail;
        let last_label_override = if overflow > 0.0 && plan.visible.last() == Some(&Some(last_ix)) {
            let has_icon = crumbs[last_ix].0.is_some();
            let min_width =
                CRUMB_PAD_W + if has_icon { CRUMB_ICON_W } else { 0.0 } + 2.0 * CRUMB_CHAR_W;
            let allowed = (widths[last_ix] - overflow).max(min_width);
            Some(truncate_crumb_label(&crumbs[last_ix].1, allowed, has_icon))
        } else {
            None
        };
        let hidden_entries: Vec<(String, PathBuf)> = plan
            .hidden
            .iter()
            .map(|&i| (crumbs[i].1.clone(), crumbs[i].2.clone()))
            .collect();
        let mut out: Vec<AnyElement> = Vec::new();
        for (pos, slot) in plan.visible.iter().enumerate() {
            if pos > 0 {
                out.push(
                    div()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .child(icon("chevron_right", 12., p.text_secondary))
                        .into_any_element(),
                );
            }
            match slot {
                None => {
                    let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
                    let probe_cell = cell.clone();
                    let menu_cell = cell.clone();
                    let hidden_items = hidden_entries.clone();
                    let crumb = div()
                        .id("crumb-ellipsis")
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(24.))
                        .px(px(8.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
                        .active(|s| s.bg(rgb(p.bg_button_pressed)))
                        .tooltip(tooltip("Rutas ocultas", p))
                        .child(bounds_probe(probe_cell))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _, _, cx| {
                                cx.stop_propagation();
                                app.open_crumb_menu(
                                    anchor_from(&menu_cell, false),
                                    hidden_items.clone(),
                                    cx,
                                );
                            }),
                        )
                        .child(div().whitespace_nowrap().child("…"));
                    out.push(crumb.into_any_element());
                }
                Some(i) => {
                    let icon_name = crumbs[*i].0;
                    let label = if *i == last_ix {
                        last_label_override
                            .clone()
                            .unwrap_or_else(|| crumbs[*i].1.clone())
                    } else {
                        crumbs[*i].1.clone()
                    };
                    let crumb_path = crumbs[*i].2.clone();
                    let target = crumb_path.clone();
                    let mut crumb = div()
                        .id(SharedString::from(format!(
                            "crumb-{i}-{}",
                            target.display()
                        )))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .h(px(24.))
                        .px(px(8.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
                        .active(|s| s.bg(rgb(p.bg_button_pressed)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _, _, cx| {
                                cx.stop_propagation();
                                app.navigate_to(target.clone(), cx);
                            }),
                        );
                    if let Some(icon_name) = icon_name {
                        crumb = crumb.child(icon(icon_name, 16., p.icon));
                    }
                    if !label.is_empty() {
                        crumb = crumb.child(div().whitespace_nowrap().child(label));
                    }
                    let drop_target = if crumb_path.starts_with(places::trash_dir()) {
                        DropTarget::Trash
                    } else {
                        DropTarget::Folder(crumb_path)
                    };
                    let crumb = attach_drop_target(crumb, p, drop_target);
                    out.push(crumb.into_any_element());
                }
            }
        }
        out
    }

    fn render_searchbox(&self, width: f32, cx: &AppCx) -> Stateful<Div> {
        let p = self.palette;
        let tab = self.tab();
        let active = self.search_active;
        let title = tab_title(&tab.path);
        let placeholder = if tab.search_scope == SearchScope::AllSubfolders {
            format!("Buscar en {title} y subcarpetas")
        } else {
            format!("Buscar en {title}")
        };
        let search_chars = if tab.filter.is_empty() {
            (((width - 70.0).max(48.0)) / 7.0).floor().max(4.0) as usize
        } else {
            (((width - 96.0).max(48.0)) / 7.0).floor().max(4.0) as usize
        };
        let options_tip = format!("Opciones de búsqueda · {}", tab.search_scope.label());
        let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let probe_cell = cell.clone();
        let menu_cell = cell.clone();
        let click_cell = cell.clone();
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
                cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                    let bounds = click_cell.get();
                    let x = f32::from(event.position.x) - f32::from(bounds.origin.x) - 8.0;
                    app.begin_search(cx);
                    app.set_search_cursor_from_click(x, search_chars, active, cx);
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
                if active {
                    let (visible, cursor, selection) = text_window(
                        &tab.filter,
                        self.search_cursor,
                        self.search_selection,
                        search_chars,
                    );
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_sm()
                            .children(text_with_cursor(&visible, cursor, selection, p)),
                    )
                } else {
                    el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(tab.filter.clone()),
                    )
                }
            })
            .child(
                div()
                    .id("search-options")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .flex_none()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .tooltip(tooltip(options_tip, p))
                    .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
                    .active(|s| s.bg(rgb(p.bg_button_pressed)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.open_search_options_menu(anchor_from(&menu_cell, true), cx);
                        }),
                    )
                    .child(icon("chevron_down", 12., p.icon_muted)),
            )
            .when(!tab.filter.is_empty(), |el| {
                el.child(
                    div()
                        .id("search-clear")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(20.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .tooltip(tooltip("Borrar búsqueda", p))
                        .hover(|s| s.bg(rgb(p.bg_crumb_hover)))
                        .active(|s| s.bg(rgb(p.bg_button_pressed)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                cx.stop_propagation();
                                app.clear_search(cx);
                            }),
                        )
                        .child(icon("dismiss", 12., p.icon_muted)),
                )
            })
            .child(icon("search", 16., p.icon_muted))
    }

    fn render_quick_search(&self) -> Stateful<Div> {
        let p = self.palette;
        let text = self.type_ahead.as_str();
        let cursor = text.len();
        div()
            .id("quick-search")
            .absolute()
            .right(px(10.))
            .bottom(px(STATUSBAR_H + 10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .w(px(220.))
            .h(px(30.))
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(p.accent))
            .shadow(menu_shadow(p))
            .occlude()
            .child(icon("search", 14., p.icon_muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_sm()
                    .children(text_with_cursor(text, cursor, None, p)),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(p.text_tertiary))
                    .child("Esc"),
            )
    }

    fn render_path_completion(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let Some(completion) = self
            .path_edit
            .as_ref()
            .and_then(|edit| edit.completion.as_ref())
        else {
            return div().into_any_element();
        };
        let anchor = self.address_bounds.get();
        let width = f32::from(anchor.size.width)
            .clamp(240.0, 560.0)
            .min((vw - 16.0).max(120.0));
        let mut left = f32::from(anchor.origin.x);
        if left + width > vw - 8.0 {
            left = (vw - 8.0 - width).max(8.0);
        }
        let rows = completion.suggestions.len();
        let footer = completion.total_matches > rows;
        let height = rows as f32 * 28.0 + 8.0 + if footer { 20.0 } else { 0.0 };
        let mut top = f32::from(anchor.origin.y + anchor.size.height) + 4.0;
        if top + height > vh - 8.0 {
            top = (f32::from(anchor.origin.y) - height - 4.0).max(8.0);
        }
        let mut children: Vec<AnyElement> = Vec::with_capacity(rows + 1);
        for (ix, suggestion) in completion.suggestions.iter().enumerate() {
            let selected = completion.selected == Some(ix);
            let icon_el: AnyElement = if suggestion.is_dir {
                folder_icon_div_sized(p, 16.).into_any_element()
            } else {
                let ext = suggestion
                    .name
                    .rsplit_once('.')
                    .map(|(_, ext)| ext.to_ascii_lowercase())
                    .unwrap_or_default();
                icon(fs::file_icon_name(false, false, &ext), 16., p.icon).into_any_element()
            };
            let tip = suggestion.path.display().to_string();
            let row = div()
                .id(("path-suggestion", ix))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .mx(px(4.))
                .px(px(8.))
                .flex_none()
                .rounded(px(4.))
                .cursor_pointer()
                .tooltip(tooltip(tip, p))
                .when(selected, |el| el.bg(rgb(p.bg_menu_hover)))
                .when(!selected, |el| el.hover(|s| s.bg(rgb(p.bg_menu_hover))))
                .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                    if *hovered {
                        app.path_completion_hover(ix, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        app.path_completion_click(ix, event.click_count, cx);
                    }),
                )
                .child(icon_el)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(suggestion.name.clone()),
                );
            children.push(row.into_any_element());
        }
        if footer {
            children.push(
                div()
                    .px(px(12.))
                    .pt(px(4.))
                    .text_xs()
                    .text_color(rgb(p.text_tertiary))
                    .child(format!(
                        "… y {} más; escribe para filtrar",
                        completion.total_matches - rows
                    ))
                    .into_any_element(),
            );
        }
        div()
            .id("path-completion")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .flex()
            .flex_col()
            .occlude()
            .py(px(4.))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border_menu))
            .rounded(px(8.))
            .shadow(menu_shadow(p))
            .children(children)
            .into_any_element()
    }

    fn render_sidebar(&self, cx: &AppCx) -> Stateful<Div> {
        let p = self.palette;
        let collapsed = self.settings.sidebar_collapsed;
        let width = sidebar_width(self);
        let current = self.tab().path.clone();
        let mut order: Vec<(usize, bool, bool)> = Vec::new();
        for (ix, place) in self.places.iter().enumerate() {
            if matches!(
                place.kind,
                PlaceKind::Home | PlaceKind::UserDir | PlaceKind::Pinned | PlaceKind::Favorite
            ) {
                order.push((ix, false, false));
            }
        }
        let mut sep = true;
        for (ix, place) in self.places.iter().enumerate() {
            if matches!(place.kind, PlaceKind::Root | PlaceKind::Mount) {
                order.push((ix, sep, false));
                sep = false;
            }
        }
        let mut sep = true;
        let mut header = true;
        for (ix, place) in self.places.iter().enumerate() {
            if matches!(place.kind, PlaceKind::Device | PlaceKind::Network) {
                order.push((ix, sep, header));
                sep = false;
                header = false;
            }
        }
        let mut sep = true;
        for (ix, place) in self.places.iter().enumerate() {
            if place.kind == PlaceKind::Trash {
                order.push((ix, sep, false));
                sep = false;
            }
        }
        let mut children: Vec<AnyElement> = Vec::new();
        for (ix, sep, header) in order {
            let place = &self.places[ix];
            let active = current == place.path;
            let path = place.path.clone();
            let is_device = matches!(place.kind, PlaceKind::Device | PlaceKind::Network);
            let mounted = place.mounted;
            let can_eject = place.can_eject;
            let can_unmount = place.can_unmount;
            let cell: BoundsCell = Rc::new(Cell::new(Bounds::default()));
            let probe_cell = cell.clone();
            let menu_cell = cell.clone();
            if sep {
                children.push(
                    div()
                        .h(px(1.))
                        .mx(px(12.))
                        .my(px(4.))
                        .flex_none()
                        .bg(rgb(p.separator))
                        .into_any_element(),
                );
            }
            if header && !collapsed {
                children.push(
                    div()
                        .px(px(12.))
                        .pt(px(4.))
                        .pb(px(2.))
                        .text_xs()
                        .text_color(rgb(p.text_tertiary))
                        .child("Dispositivos")
                        .into_any_element(),
                );
            }
            let icon_color = place_icon_color(place.icon, p);
            if collapsed {
                let label = place_label(&place.label);
                let tip = if mounted {
                    label.to_string()
                } else {
                    format!("Montar {label}")
                };
                let row = div()
                    .id(("place", ix))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .mx(px(6.))
                    .my(px(1.))
                    .flex_none()
                    .rounded(px(4.))
                    .tooltip(tooltip(tip, p))
                    .when(active, |el| {
                        el.bg(rgb(p.bg_sidebar_selected))
                            .hover(|s| s.bg(rgb(p.bg_sidebar_selected_hover)))
                    })
                    .when(!active, |el| el.hover(|s| s.bg(rgb(p.bg_sidebar_hover))))
                    .when(!mounted, |el| el.opacity(0.7))
                    .cursor_pointer()
                    .active(|s| s.opacity(0.85))
                    .child(bounds_probe(probe_cell))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, _, cx| {
                            if is_device || !mounted {
                                app.mount_place(ix, cx);
                            } else {
                                app.cancel_path_edit(cx);
                                app.blur_search(cx);
                                app.navigate_to(path.clone(), cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.open_place_menu(anchor_from(&menu_cell, false), ix, cx);
                        }),
                    )
                    .child(icon(place.icon, 16., icon_color));
                let row = match place_drop_target(place) {
                    Some(target) => attach_drop_target(row, p, target),
                    None => row,
                };
                children.push(row.into_any_element());
                continue;
            }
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
                .when(!mounted, |el| el.opacity(0.7))
                .cursor_pointer()
                .active(|s| s.opacity(0.85))
                .child(bounds_probe(probe_cell))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, _, cx| {
                        if is_device || !mounted {
                            app.mount_place(ix, cx);
                        } else {
                            app.cancel_path_edit(cx);
                            app.blur_search(cx);
                            app.navigate_to(path.clone(), cx);
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.open_place_menu(anchor_from(&menu_cell, false), ix, cx);
                    }),
                )
                .child(icon(place.icon, 16., icon_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(place_label(&place.label)),
                );
            if mounted && (can_eject || can_unmount) {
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
                        .active(|s| s.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _, _, cx| {
                                cx.stop_propagation();
                                app.unmount_place(eject_path.clone(), can_eject, cx);
                            }),
                        )
                        .child(icon("eject", 14., p.icon_muted)),
                );
            }
            let row = match place_drop_target(place) {
                Some(target) => attach_drop_target(row, p, target),
                None => row,
            };
            children.push(row.into_any_element());
        }
        let toggle = div()
            .id("sidebar-toggle")
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .flex_none()
            .rounded(px(4.))
            .cursor_pointer()
            .tooltip(tooltip(
                if collapsed {
                    "Expandir barra lateral"
                } else {
                    "Contraer barra lateral"
                },
                p,
            ))
            .hover(|s| s.bg(rgb(p.bg_sidebar_hover)))
            .active(|s| s.opacity(0.85))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.toggle_sidebar_collapsed(cx)),
            )
            .child(icon("panel_right", 16., p.icon_muted));
        let footer = div()
            .flex()
            .items_center()
            .flex_none()
            .pt(px(4.))
            .when(collapsed, |el| el.justify_center())
            .when(!collapsed, |el| el.justify_end().px(px(8.)))
            .child(toggle);
        div()
            .id("sidebar")
            .relative()
            .flex()
            .flex_col()
            .w(px(width))
            .flex_none()
            .h_full()
            .bg(rgb(p.bg_sidebar))
            .border_r_1()
            .border_color(rgb(p.border_subtle))
            .py(px(4.))
            .child(
                div()
                    .id("sidebar-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(children),
            )
            .child(footer)
            .when(!collapsed, |el| {
                el.child(
                    div()
                        .id("sidebar-resize")
                        .absolute()
                        .top_0()
                        .right_0()
                        .w(px(5.))
                        .h_full()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .hover(|s| s.bg(rgb(p.border_strong)))
                        .on_drag(SidebarDrag, |_, _, _, cx| cx.new(|_| EmptyView)),
                )
            })
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let app_weak = cx.entity().downgrade();
        let list_view = keyed_view(window, cx, "file-list-view", || {
            FileList::new(app_weak.clone())
        });
        let mut row = div().flex().flex_1().min_w_0().min_h_0().child(list_view);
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
            let kind = file_kind::describe_entry_details(entry);
            let modified = entry
                .modified
                .map(fs::format_date)
                .unwrap_or_else(|| "—".into());
            let size = if entry.is_dir() {
                None
            } else {
                Some(format_size_es(entry.size))
            };
            let trash_info = if entry.path.starts_with(places::trash_dir()) {
                ops::trash_info(&entry.path)
            } else {
                None
            };
            let location = entry
                .path
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default();
            let path = entry.path.clone();
            let app: &App = cx;
            let label_w = if trash_info.is_some() { 112.0 } else { 84.0 };
            let mut detail_rows: Vec<AnyElement> = Vec::new();
            detail_rows.push(detail_row_w("Tipo", kind, label_w, p).into_any_element());
            if let Some((original, date)) = trash_info {
                detail_rows.push(
                    detail_row_w("Ruta original", original.display().to_string(), label_w, p)
                        .into_any_element(),
                );
                if !date.trim().is_empty() {
                    detail_rows.push(
                        detail_row_w("Eliminación", format_trash_date(&date), label_w, p)
                            .into_any_element(),
                    );
                }
            } else {
                detail_rows
                    .push(detail_row_w("Ubicación", location, label_w, p).into_any_element());
            }
            if let Some(size) = size {
                detail_rows.push(detail_row_w("Tamaño", size, label_w, p).into_any_element());
            }
            detail_rows.push(detail_row_w("Modificado", modified, label_w, p).into_any_element());
            children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(12.))
                    .child(
                        div().flex().justify_center().py(px(8.)).child(
                            file_thumb(entry, 48., &self.thumbs, self.settings.previews)
                                .unwrap_or_else(|| file_icon_sized(entry, p, 48., app)),
                        ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .children(detail_rows)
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
                            .active(|s| s.bg(rgb(p.bg_button_pressed)))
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

    fn render_preview_pane(&self, cx: &mut Context<Self>) -> Div {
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
            let kind = file_kind::describe_entry_details(entry);
            let size = if entry.is_dir() {
                None
            } else {
                Some(format_size_es(entry.size))
            };
            let preview = self
                .preview_image
                .as_ref()
                .filter(|(path, _)| *path == entry.path)
                .map(|(_, image)| image.clone());
            let preview_box = match preview {
                Some(image) => img(image)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => file_icon_sized(entry, p, 64., cx),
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
                            .h(px(200.))
                            .rounded(px(4.))
                            .bg(rgb(p.bg_row_hover))
                            .overflow_hidden()
                            .child(preview_box),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_center()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(detail_row_w("Tipo", kind, 84.0, p))
                    .when_some(size, |el, size| {
                        el.child(detail_row_w("Tamaño", size, 84.0, p))
                    })
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .w_full()
                    .min_w_0()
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

    fn render_picker_bar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let Some(picker) = self.picker.as_ref() else {
            return div();
        };
        let request = &picker.request;
        let mut left = div().flex().items_center().gap(px(8.)).flex_1().min_w_0();
        if request.kind == PickerKind::SaveFile {
            left = left.child(div().flex_none().text_sm().child("Nombre:"));
            let filename = picker.filename.as_str();
            let cursor = picker.filename_cursor.min(filename.len());
            let selection = picker.filename_selection;
            let (visible, cursor, selection) = text_window(filename, cursor, selection, 64);
            let bounds = picker.filename_bounds.clone();
            left = left.child(
                div()
                    .id("picker-filename")
                    .relative()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(rgb(p.bg_input))
                    .border_1()
                    .border_color(rgb(p.accent))
                    .cursor_text()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.picker_filename_mouse_down(event, cx);
                        }),
                    )
                    .child(bounds_probe(bounds))
                    .when(filename.is_empty(), |el| {
                        el.child(cursor_div(p)).child(
                            div()
                                .text_sm()
                                .text_color(rgb(p.text_tertiary))
                                .child("Escribe un nombre de archivo"),
                        )
                    })
                    .when(!filename.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_sm()
                                .children(text_with_cursor(&visible, cursor, selection, p)),
                        )
                    }),
            );
        } else if request.kind == PickerKind::SaveFiles {
            let names = if request.files.is_empty() {
                request.current_name.clone().unwrap_or_default()
            } else {
                request.files.join(", ")
            };
            let count = if request.files.is_empty() {
                usize::from(request.current_name.is_some())
            } else {
                request.files.len()
            };
            left = left.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(p.text_secondary))
                    .child(format!(
                        "Se guardarán {count} archivos en la carpeta actual: {names}"
                    )),
            );
        } else if request.directory {
            left = left.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(p.text_secondary))
                    .child("Selecciona una carpeta o usa la carpeta actual."),
            );
        } else {
            left = left.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(p.text_secondary))
                    .child(if request.multiple {
                        "Selecciona uno o varios archivos."
                    } else {
                        "Selecciona un archivo."
                    }),
            );
        }
        let accept_label = picker.accept_label();
        let error = picker.error.clone();
        let content = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(52.))
            .px(px(12.))
            .child(left)
            .child(dialog_button(
                p,
                "picker-cancel",
                "Cancelar",
                DialogButtonKind::Secondary,
                true,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel_picker(cx);
                }),
            ))
            .child(dialog_button(
                p,
                "picker-accept",
                accept_label,
                DialogButtonKind::Primary,
                true,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.accept_picker(cx);
                }),
            ));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .bg(rgb(p.bg_address_row))
            .border_t_1()
            .border_color(rgb(p.separator))
            .child(content)
            .when_some(error, |el, message| {
                el.child(
                    div()
                        .id("picker-error")
                        .px(px(12.))
                        .pb(px(8.))
                        .text_xs()
                        .text_color(rgb(p.danger))
                        .child(message),
                )
            })
    }

    fn render_statusbar(&self, cx: &AppCx) -> Div {
        let p = self.palette;
        let summary = self.status_summary();
        let summary_text = if summary.searching || summary.search_loading {
            summary.text.clone()
        } else if summary.selected == 0 {
            let mut parts: Vec<String> = Vec::new();
            if summary.folders > 0 {
                parts.push(format!(
                    "{} {}",
                    summary.folders,
                    if summary.folders == 1 {
                        "carpeta"
                    } else {
                        "carpetas"
                    }
                ));
            }
            if summary.files > 0 {
                parts.push(format!(
                    "{} {}: {}",
                    summary.files,
                    if summary.files == 1 {
                        "archivo"
                    } else {
                        "archivos"
                    },
                    format_size_pair(summary.total_bytes)
                ));
            }
            if parts.is_empty() {
                "0 elementos".to_string()
            } else {
                parts.join("  |  ")
            }
        } else if summary.selected == 1 {
            let name = summary.selected_name.clone().unwrap_or_default();
            let kind = summary.selected_kind.clone().unwrap_or_default();
            let base = match summary.selected_size {
                Some(size) => format!("«{name}»  |  {}  |  {kind}", format_size_pair(size)),
                None => format!("«{name}»  |  {kind}"),
            };
            let trash_detail = self.tab().visible.iter().find_map(|&ix| {
                let entry = self.tab().entries.get(ix)?;
                if !self.tab().selected.contains(&entry.path)
                    || !entry.path.starts_with(places::trash_dir())
                {
                    return None;
                }
                let (original, date) = ops::trash_info(&entry.path)?;
                if date.trim().is_empty() {
                    Some(format!("  |  Ruta original: {}", original.display()))
                } else {
                    Some(format!(
                        "  |  Ruta original: {}  |  Eliminación: {}",
                        original.display(),
                        format_trash_date(&date)
                    ))
                }
            });
            match trash_detail {
                Some(extra) => format!("{base}{extra}"),
                None => base,
            }
        } else {
            let mut parts: Vec<String> = Vec::new();
            if summary.selected_folders > 0 {
                parts.push(format!(
                    "{} {}",
                    summary.selected_folders,
                    if summary.selected_folders == 1 {
                        "carpeta"
                    } else {
                        "carpetas"
                    }
                ));
            }
            if summary.selected_files > 0 {
                parts.push(format!(
                    "{} {}: {}",
                    summary.selected_files,
                    if summary.selected_files == 1 {
                        "archivo"
                    } else {
                        "archivos"
                    },
                    format_size_pair(summary.selected_bytes)
                ));
            }
            if parts.is_empty() {
                format!("{} elementos seleccionados", summary.selected_count)
            } else {
                parts.join("  |  ")
            }
        };
        let view_mode = self.tab().view_mode;
        let progress = self.progress.as_ref().map(|op| {
            let ratio = if op.total > 0 {
                (op.done.min(op.total) as f32) / (op.total as f32)
            } else {
                0.0
            };
            (op.label.clone(), ratio)
        });
        let sort_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let view_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let more_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let sort_cell = sort_bounds.clone();
        let view_cell = view_bounds.clone();
        let more_cell = more_bounds.clone();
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
                    .active(|s| s.bg(rgb(p.bg_button_pressed)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, _, cx| app.set_view_mode(mode, cx)),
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
                    .flex_1()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(summary_text))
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
                                .min_w_0()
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
                    .child(status_menu_button(
                        p,
                        "status-sort",
                        "Ordenar",
                        sort_bounds,
                        cx.listener(move |app, _, _, cx| {
                            let anchor = anchor_from(&sort_cell, false);
                            app.open_sort_menu(anchor, cx);
                        }),
                    ))
                    .child(status_menu_button(
                        p,
                        "status-view",
                        "Ver",
                        view_bounds,
                        cx.listener(move |app, _, _, cx| {
                            let anchor = anchor_from(&view_cell, false);
                            app.open_view_menu(anchor, cx);
                        }),
                    ))
                    .child(
                        div()
                            .id("status-more")
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .tooltip(tooltip("Más opciones", p))
                            .hover(|s| s.bg(rgb(p.bg_button_hover)))
                            .active(|s| s.bg(rgb(p.bg_button_pressed)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |app, _, _, cx| {
                                    let anchor = anchor_from(&more_cell, true);
                                    app.open_more_menu(anchor, cx);
                                }),
                            )
                            .child(bounds_probe(more_bounds))
                            .child(icon("more_horizontal", 16., p.icon_muted)),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(14.))
                            .mx(px(6.))
                            .flex_none()
                            .bg(rgb(p.separator)),
                    )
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

    fn render_properties(
        &self,
        props: &PropertiesState,
        viewport_h: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let reserved = if props.error.is_some() { 290.0 } else { 196.0 };
        let content_max_h = (viewport_h - reserved).clamp(200.0, 560.0);
        let size = if props.loading {
            Some("Calculando…".to_string())
        } else {
            props.size.map(format_size_es_pair)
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
        let dirty = !props.multiple && props.edit_mode != props.mode;
        let mut info: Vec<AnyElement> = Vec::new();
        info.push(props_row("Nombre", p, props.name.clone()).into_any_element());
        info.push(props_row("Tipo", p, props.kind.to_string()).into_any_element());
        if let Some(target) = props.link_target.as_ref() {
            info.push(props_row("Destino", p, target.clone()).into_any_element());
        }
        if let Some(status) = props.link_status.as_ref() {
            info.push(props_row("Estado del enlace", p, status.clone()).into_any_element());
        }
        if props.multiple || props.path.as_os_str().is_empty() {
            info.push(props_row("Ubicación", p, props.location.clone()).into_any_element());
        } else {
            let path_text = props.path.display().to_string();
            info.push(
                props_row(
                    "Ruta completa",
                    p,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .id("props-path-value")
                                .flex_1()
                                .min_w_0()
                                .tooltip(tooltip(path_text.clone(), p))
                                .child(path_text),
                        )
                        .child(
                            div()
                                .id("props-copy-path")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(22.))
                                .flex_none()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .tooltip(tooltip("Copiar ruta", p))
                                .hover(|s| s.bg(rgb(p.bg_button_hover)))
                                .active(|s| s.bg(rgb(p.bg_button_pressed)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.copy_properties_path(cx);
                                    }),
                                )
                                .child(icon("copy", 14., p.icon_muted)),
                        ),
                )
                .into_any_element(),
            );
        }
        if let Some(size) = size {
            info.push(props_row("Tamaño", p, size).into_any_element());
        }
        if props.is_dir && !props.multiple {
            let contains = match (props.items, props.files, props.folders) {
                (Some(items), Some(files), Some(folders)) => {
                    format!("{items} elementos ({files} archivos, {folders} carpetas)")
                }
                _ if props.loading => "Calculando…".to_string(),
                _ => "—".to_string(),
            };
            info.push(props_row("Contiene", p, contains).into_any_element());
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
            info.push(props_row("Espacio disponible", p, free).into_any_element());
            info.push(props_row("Capacidad", p, total).into_any_element());
        }
        if !props.multiple {
            if !props.owner.is_empty() {
                info.push(
                    props_row(
                        "Propietario",
                        p,
                        format!("{} ({})", props.owner, props.owner_id),
                    )
                    .into_any_element(),
                );
            }
            if !props.group.is_empty() {
                info.push(
                    props_row("Grupo", p, format!("{} ({})", props.group, props.group_id))
                        .into_any_element(),
                );
            }
        }
        let mut content: Vec<AnyElement> = Vec::new();
        content.push(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_none()
                .child(props_section_title(p, "Información"))
                .children(info)
                .into_any_element(),
        );
        if !props.multiple {
            let live_perm = props::format_permissions(props.edit_mode);
            let live_octal = format!("{:04o}", props.edit_mode & 0o7777);
            let exec_on = props.edit_mode & 0o111 != 0;
            let editable = !props.is_symlink;
            let mut grid = div().flex().flex_col().gap(px(2.)).pt(px(2.)).child(
                div()
                    .flex()
                    .items_center()
                    .h(px(18.))
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(px(68.))
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(p.text_tertiary))
                            .child("Lectura"),
                    )
                    .child(
                        div()
                            .w(px(68.))
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(p.text_tertiary))
                            .child("Escritura"),
                    )
                    .child(
                        div()
                            .w(px(68.))
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(p.text_tertiary))
                            .child("Ejecución"),
                    ),
            );
            let classes: [(&'static str, u32, [&'static str; 3]); 3] = [
                (
                    "Propietario",
                    6,
                    [
                        "Lectura del propietario",
                        "Escritura del propietario",
                        "Ejecución del propietario",
                    ],
                ),
                (
                    "Grupo",
                    3,
                    [
                        "Lectura del grupo",
                        "Escritura del grupo",
                        "Ejecución del grupo",
                    ],
                ),
                (
                    "Otros",
                    0,
                    [
                        "Lectura para otros",
                        "Escritura para otros",
                        "Ejecución para otros",
                    ],
                ),
            ];
            for (row_ix, (label, shift, tips)) in classes.into_iter().enumerate() {
                let mut row = div()
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .child(div().flex_1().text_sm().child(label));
                for (col_ix, (bit, tip)) in [(0o4u32, tips[0]), (0o2, tips[1]), (0o1, tips[2])]
                    .into_iter()
                    .enumerate()
                {
                    let mask = bit << shift;
                    let checked = props.edit_mode & mask != 0;
                    let mut cell = div()
                        .id(("perm-cell", row_ix * 4 + col_ix))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .rounded(px(4.))
                        .tooltip(tooltip(tip, p))
                        .child(perm_box(p, checked));
                    if editable {
                        cell = cell
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.bg_button_hover)))
                            .active(|s| s.bg(rgb(p.bg_button_pressed)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_properties_bit(mask, cx);
                                }),
                            );
                    } else {
                        cell = cell.opacity(0.55);
                    }
                    row = row.child(
                        div()
                            .w(px(68.))
                            .flex()
                            .items_center()
                            .flex_none()
                            .child(cell),
                    );
                }
                grid = grid.child(row);
            }
            let mut permissions = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_none()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(props_section_title(p, "Permisos"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .when(dirty, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(p.accent))
                                            .child("Sin aplicar"),
                                    )
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(if dirty {
                                            p.accent
                                        } else {
                                            p.text_secondary
                                        }))
                                        .child(format!("{live_perm} ({live_octal})")),
                                ),
                        ),
                )
                .child(grid);
            if props.is_symlink {
                permissions = permissions.child(
                    div()
                        .mt(px(2.))
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(
                            "Los permisos de un acceso directo no se pueden cambiar; se aplican al destino.",
                        ),
                );
            } else if !props.is_dir {
                permissions = permissions
                    .child(
                        div()
                            .id("props-exec")
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .mt(px(2.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.bg_menu_hover)))
                            .active(|s| s.bg(rgb(p.bg_menu_pressed)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    let next = this
                                        .properties
                                        .as_ref()
                                        .is_some_and(|state| state.edit_mode & 0o111 == 0);
                                    this.set_properties_executable(next, cx);
                                }),
                            )
                            .child(perm_box(p, exec_on))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .child("Permitir que este archivo se ejecute como un programa"),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(28.))
                            .text_xs()
                            .text_color(rgb(p.text_tertiary))
                            .child(
                                "Permitir la ejecución de programas no confiables puede ser peligroso.",
                            ),
                    );
            }
            content.push(props_divider(p).into_any_element());
            content.push(permissions.into_any_element());
        }
        content.push(props_divider(p).into_any_element());
        content.push(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_none()
                .child(props_section_title(p, "Fechas"))
                .child(props_row("Creado", p, created))
                .child(props_row("Modificado", p, modified))
                .child(props_row("Accedido", p, accessed))
                .into_any_element(),
        );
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
                .gap(px(14.))
                .px(px(20.))
                .pb(px(10.))
                .child(props_icon(props.icon, props.is_dir, 48., p, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(props.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .text_color(rgb(p.text_secondary))
                                .child(props.kind.to_string()),
                        ),
                )
                .into_any_element(),
        );
        children.push(props_divider(p).into_any_element());
        children.push(
            div()
                .id("props-content")
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(20.))
                .py(px(8.))
                .max_h(px(content_max_h))
                .overflow_y_scroll()
                .children(content)
                .into_any_element(),
        );
        if let Some(error) = props.error.as_ref() {
            children.push(
                div()
                    .mx(px(20.))
                    .mb(px(8.))
                    .px(px(10.))
                    .py(px(8.))
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .flex_none()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(p.danger))
                    .child(icon("error_circle", 16., p.danger))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(rgb(p.danger))
                            .child(error.clone()),
                    )
                    .into_any_element(),
            );
        }
        children.push(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .px(px(20.))
                .py(px(12.))
                .flex_none()
                .border_t_1()
                .border_color(rgb(p.separator))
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
                    dirty,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.apply_properties(false, cx);
                    }),
                ))
                .child(dialog_button(
                    p,
                    "props-ok",
                    "Aceptar",
                    DialogButtonKind::Primary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.apply_properties(true, cx);
                    }),
                ))
                .into_any_element(),
        );
        overlay(
            "props-overlay",
            p,
            dialog_shell(p, "props-dialog", 500.0, children),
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
                        .active(|s| s.bg(rgb(p.bg_menu_pressed)))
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
                        .rounded(px(4.))
                        .px(px(4.))
                        .py(px(2.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.bg_button_hover)))
                        .active(|s| s.bg(rgb(p.bg_button_pressed)))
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

    fn render_bulk_rename(
        &self,
        dialog: &BulkRenameDialog,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let template = dialog.template.as_str();
        let cursor = dialog.cursor.min(template.len());
        let selection = dialog.selection;
        let (visible, cursor, selection) = text_window(template, cursor, selection, 64);
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            dialog_header(
                p,
                "Renombrar en lote",
                "bulk-close",
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_bulk_rename(cx);
                }),
            )
            .into_any_element(),
        );
        children.push(
            div()
                .px(px(16.))
                .pb(px(8.))
                .text_sm()
                .text_color(rgb(p.text_secondary))
                .child(
                    "Plantilla: {nombre} (sin extensión), {ext} (sin punto), {n} (contador), {n:03} (con ceros), {completo} (nombre con extensión). Si no usas {ext} ni {completo}, se conserva la extensión.",
                )
                .into_any_element(),
        );
        let input = div()
            .id("bulk-template-input")
            .flex()
            .items_center()
            .h(px(32.))
            .w_full()
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(p.accent))
            .cursor_text()
            .when(template.is_empty(), |el| {
                el.child(cursor_div(p)).child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.text_tertiary))
                        .child("Plantilla de nombre"),
                )
            })
            .when(!template.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_sm()
                        .children(text_with_cursor(&visible, cursor, selection, p)),
                )
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        children.push(div().px(px(16.)).child(input).into_any_element());
        children.push(
            div()
                .px(px(16.))
                .pt(px(10.))
                .pb(px(4.))
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child("Vista previa")
                .child(format!("{} cambios", dialog.preview.valid_count))
                .into_any_element(),
        );
        if let Some(error) = dialog
            .preview
            .template_error
            .as_ref()
            .or(dialog.error.as_ref())
        {
            children.push(
                div()
                    .px(px(16.))
                    .pb(px(4.))
                    .text_xs()
                    .text_color(rgb(p.danger))
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for row in &dialog.preview.rows {
            let mut line = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .w_full();
            line = line
                .child(
                    div()
                        .w(px(220.))
                        .flex_none()
                        .truncate()
                        .text_sm()
                        .child(row.old_name.clone()),
                )
                .child(icon("arrow_right", 12., p.icon_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(if row.changed { p.text } else { p.text_tertiary }))
                        .child(if row.new_name.is_empty() {
                            "—".to_string()
                        } else {
                            row.new_name.clone()
                        }),
                );
            if let Some(error) = row.error.as_ref() {
                line = line.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(p.danger))
                        .child(error.clone()),
                );
            } else if !row.changed {
                line = line.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(p.text_tertiary))
                        .child("sin cambios"),
                );
            }
            rows.push(line.into_any_element());
        }
        children.push(
            div()
                .px(px(10.))
                .child(
                    div()
                        .id("bulk-preview")
                        .flex()
                        .flex_col()
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .children(rows),
                )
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
                    "bulk-cancel",
                    "Cancelar",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_bulk_rename(cx);
                    }),
                ))
                .child(dialog_button(
                    p,
                    "bulk-ok",
                    "Renombrar",
                    DialogButtonKind::Primary,
                    dialog.preview.can_apply,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.apply_bulk_rename(cx);
                    }),
                ))
                .into_any_element(),
        );
        overlay(
            "bulk-overlay",
            p,
            dialog_shell(p, "bulk-dialog", 620.0, children),
        )
    }

    fn render_pattern_dialog(
        &self,
        dialog: &PatternDialog,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let matches = self.pattern_match_count();
        let query = dialog.query.as_str();
        let cursor = dialog.cursor.min(query.len());
        let selection = dialog.selection;
        let (visible, cursor, selection) = text_window(query, cursor, selection, 56);
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            dialog_header(
                p,
                "Seleccionar por patrón",
                "pattern-close",
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_pattern_dialog(cx);
                }),
            )
            .into_any_element(),
        );
        children.push(
            div()
                .px(px(16.))
                .pb(px(8.))
                .text_sm()
                .text_color(rgb(p.text_secondary))
                .child(
                    "Selecciona los elementos visibles que coincidan. Usa * y ?; sin comodines se busca en cualquier parte del nombre.",
                )
                .into_any_element(),
        );
        let input = div()
            .id("pattern-input")
            .flex()
            .items_center()
            .h(px(32.))
            .w_full()
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(p.accent))
            .cursor_text()
            .when(query.is_empty(), |el| {
                el.child(cursor_div(p)).child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.text_tertiary))
                        .child("Patrón, p. ej. *.txt"),
                )
            })
            .when(!query.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_sm()
                        .children(text_with_cursor(&visible, cursor, selection, p)),
                )
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        children.push(div().px(px(16.)).child(input).into_any_element());
        children.push(
            div()
                .px(px(16.))
                .pt(px(10.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(pattern_checkbox(
                    p,
                    "pattern-case",
                    "Coincidir mayúsculas/minúsculas",
                    dialog.case_sensitive,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_pattern_case(cx);
                    }),
                ))
                .child(pattern_checkbox(
                    p,
                    "pattern-add",
                    "Agregar a la selección actual",
                    dialog.add_to_selection,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_pattern_add(cx);
                    }),
                ))
                .into_any_element(),
        );
        let hint = if dialog.query.trim().is_empty() {
            "Escribe un patrón para seleccionar".to_string()
        } else if matches == 1 {
            "1 coincidencia".to_string()
        } else {
            format!("{matches} coincidencias")
        };
        children.push(
            div()
                .px(px(16.))
                .pt(px(10.))
                .text_xs()
                .text_color(rgb(if matches == 0 && !dialog.query.trim().is_empty() {
                    p.danger
                } else {
                    p.text_secondary
                }))
                .child(hint)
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
                    "pattern-cancel",
                    "Cancelar",
                    DialogButtonKind::Secondary,
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_pattern_dialog(cx);
                    }),
                ))
                .child(dialog_button(
                    p,
                    "pattern-ok",
                    "Seleccionar",
                    DialogButtonKind::Primary,
                    !dialog.query.trim().is_empty(),
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.apply_pattern_dialog(cx);
                    }),
                ))
                .into_any_element(),
        );
        overlay(
            "pattern-overlay",
            p,
            dialog_shell(p, "pattern-dialog", 460.0, children),
        )
    }

    fn render_tab_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(panel) = self.tab_panel.as_ref() else {
            return div().into_any_element();
        };
        let viewport_h = f32::from(window.viewport_size().height);
        let filtered = self.filtered_tab_indices();
        let list_h = if filtered.is_empty() {
            80.0
        } else {
            tab_panel_list_height(filtered.len(), viewport_h)
        };
        let content_h = filtered.len() as f32 * TAB_PANEL_ROW_H;
        let max_scroll = if filtered.is_empty() {
            0.0
        } else {
            tab_panel_max_scroll(filtered.len(), viewport_h)
        };
        self.tab_panel_max_scroll.set(max_scroll);
        let scroll = panel.scroll.clamp(0.0, max_scroll);
        let query = panel.query.as_str();
        let query_cursor = panel.cursor.min(panel.query.len());
        let query_selection = panel.selection;
        let highlight = panel.highlight;
        let search_chars = (((TAB_PANEL_W - 64.0).max(80.0)) / 7.0).floor().max(8.0) as usize;
        let panel_right = CAPTION_W * 3.0 + 6.0;
        let panel_top = TITLEBAR_H - 2.0;
        let mut search_children: Vec<AnyElement> = Vec::new();
        search_children.push(icon("search", 14., p.icon_muted).into_any_element());
        if query.is_empty() {
            search_children.push(cursor_div(p).into_any_element());
            search_children.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(p.text_tertiary))
                    .child("Buscar pestañas")
                    .into_any_element(),
            );
        } else {
            let (visible, cursor, selection) =
                text_window(query, query_cursor, query_selection, search_chars);
            search_children.push(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_sm()
                    .children(text_with_cursor(&visible, cursor, selection, p))
                    .into_any_element(),
            );
            search_children.push(
                div()
                    .id("tab-panel-clear")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .flex_none()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .tooltip(tooltip("Borrar búsqueda", p))
                    .hover(|s| s.bg(rgb(p.bg_tab_close_hover)))
                    .active(|s| s.bg(rgb(p.bg_tab_pressed)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| {
                            cx.stop_propagation();
                            app.set_tab_panel_query(String::new(), cx);
                        }),
                    )
                    .child(icon("dismiss", 10., p.icon_muted))
                    .into_any_element(),
            );
        }
        let search_box = div()
            .id("tab-panel-search")
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(32.))
            .w_full()
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.bg_input))
            .border_1()
            .border_color(rgb(p.accent))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .children(search_children);
        let mut rows: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        for (pos, &ix) in filtered.iter().enumerate() {
            let tab = &self.tabs[ix];
            let active = ix == self.active;
            let is_home = tab.path == places::home_dir();
            let is_trash = tab.path.starts_with(places::trash_dir());
            let title = tab_title(&tab.path);
            let subtitle = tab.path.display().to_string();
            let highlighted = highlight == Some(pos);
            let group = SharedString::from(format!("tab-panel-row-{pos}"));
            let row_icon: AnyElement = if is_home {
                icon("home", 16., place_icon_color("home", p)).into_any_element()
            } else if is_trash {
                icon("delete", 16., p.icon).into_any_element()
            } else {
                folder_icon(p).into_any_element()
            };
            let close_id = SharedString::from(format!("tab-panel-close-{pos}"));
            let row = div()
                .id(("tab-panel-row", pos))
                .group(group)
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(TAB_PANEL_ROW_H))
                .w_full()
                .flex_none()
                .px(px(8.))
                .cursor_pointer()
                .when(highlighted, |el| el.bg(rgb(p.bg_menu_hover)))
                .when(!highlighted, |el| el.hover(|s| s.bg(rgb(p.bg_menu_hover))))
                .active(|s| s.bg(rgb(p.bg_menu_pressed)))
                .on_hover(cx.listener(move |app, hovered: &bool, window, cx| {
                    if *hovered {
                        app.set_tab_panel_hover(pos, f32::from(window.viewport_size().height), cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.select_tab(ix, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.close_tab_from_panel(ix, window, cx);
                    }),
                )
                .child(row_icon)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.))
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                                .text_color(rgb(p.text))
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .id(close_id)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .flex_none()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .tooltip(tooltip("Cerrar la pestaña", p))
                        .hover(|s| s.bg(rgb(p.bg_tab_close_hover)))
                        .active(|s| s.bg(rgb(p.bg_tab_pressed)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _, window, cx| {
                                cx.stop_propagation();
                                app.close_tab_from_panel(ix, window, cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(|_, _, _, cx| {
                                cx.stop_propagation();
                            }),
                        )
                        .child(icon("dismiss", 12., p.icon_muted)),
                );
            rows.push(row.into_any_element());
        }
        let list_content = if filtered.is_empty() {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(list_h))
                .w_full()
                .flex_none()
                .text_sm()
                .text_color(rgb(p.text_secondary))
                .child("No hay pestañas que coincidan")
                .into_any_element()
        } else {
            let scrollbar = if max_scroll > 0.5 {
                let track_h = (list_h - 8.0).max(1.0);
                let visible_ratio = if content_h > 0.0 {
                    (list_h / content_h).clamp(0.08, 1.0)
                } else {
                    1.0
                };
                let thumb_h = (track_h * visible_ratio).clamp(24.0, track_h);
                let travel = (track_h - thumb_h).max(0.0);
                let thumb_top = if max_scroll > 0.0 && travel > 0.0 {
                    (scroll / max_scroll).clamp(0.0, 1.0) * travel
                } else {
                    0.0
                };
                let track_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
                let probe_bounds = track_bounds.clone();
                let click_bounds = track_bounds.clone();
                let drag_bounds = track_bounds.clone();
                let thumb_bounds = track_bounds.clone();
                let grab = Rc::new(Cell::new(0.0));
                let grab_down = grab.clone();
                let grab_drag = grab.clone();
                let thumb = div()
                    .id("tab-panel-thumb")
                    .absolute()
                    .left(px(3.))
                    .right(px(3.))
                    .top(px(4.0 + thumb_top))
                    .h(px(thumb_h))
                    .rounded(px(3.))
                    .bg(rgb(p.scrollbar))
                    .hover(|s| s.bg(rgb(p.scrollbar_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let bounds = thumb_bounds.get();
                            let thumb_top_abs = f32::from(bounds.origin.y) + 4.0 + thumb_top;
                            grab_down.set(f32::from(event.position.y) - thumb_top_abs);
                        }),
                    )
                    .on_drag(
                        TabPanelScrollDrag {
                            bounds: drag_bounds,
                            max_scroll,
                            thumb_h,
                            grab: grab_drag,
                        },
                        |_, _, _, cx| cx.new(|_| EmptyView),
                    );
                Some(
                    div()
                        .id("tab-panel-track")
                        .relative()
                        .w(px(12.))
                        .h(px(list_h))
                        .flex_none()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let bounds = click_bounds.get();
                                let top = f32::from(bounds.origin.y) + 4.0;
                                let track_h = (f32::from(bounds.size.height) - 8.0).max(1.0);
                                let travel = (track_h - thumb_h).max(0.0);
                                if travel <= 0.0 || max_scroll <= 0.0 {
                                    return;
                                }
                                let y = f32::from(event.position.y) - top - thumb_h / 2.0;
                                let ratio = (y / travel).clamp(0.0, 1.0);
                                this.set_tab_panel_scroll(ratio * max_scroll, cx);
                            }),
                        )
                        .child(bounds_probe(probe_bounds))
                        .child(thumb)
                        .into_any_element(),
                )
            } else {
                None
            };
            div()
                .relative()
                .flex()
                .w_full()
                .h(px(list_h))
                .flex_none()
                .overflow_hidden()
                .child(
                    div()
                        .id("tab-panel-list")
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .on_scroll(cx.listener(|app, event: &ScrollEvent, _, cx| {
                            let delta = event.delta.pixel_delta(px(24.));
                            let dy = f32::from(delta.y);
                            if dy.abs() > 0.01 {
                                app.scroll_tab_panel(dy, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .child(
                            div()
                                .absolute()
                                .top(px(-scroll))
                                .left_0()
                                .right_0()
                                .flex()
                                .flex_col()
                                .children(rows),
                        ),
                )
                .when_some(scrollbar, |el, bar| el.child(bar))
                .into_any_element()
        };
        let new_tab = div()
            .id("tab-panel-new")
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(40.))
            .w_full()
            .flex_none()
            .px(px(10.))
            .border_t_1()
            .border_color(rgb(p.separator))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.bg_menu_hover)))
            .active(|s| s.bg(rgb(p.bg_menu_pressed)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.new_tab(cx);
                }),
            )
            .child(icon("add", 14., p.accent))
            .child(div().flex_1().min_w_0().truncate().child("Nueva pestaña"))
            .child(div().text_color(rgb(p.text_tertiary)).child("Ctrl+T"));
        let panel_el = div()
            .id("tab-panel")
            .absolute()
            .top(px(panel_top))
            .right(px(panel_right))
            .w(px(TAB_PANEL_W))
            .flex()
            .flex_col()
            .rounded(px(8.))
            .bg(rgb(p.bg_menu))
            .border_1()
            .border_color(rgb(p.border_menu))
            .shadow(menu_shadow(p))
            .overflow_hidden()
            .text_xs()
            .text_color(rgb(p.text))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_scroll(cx.listener(|app, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(24.));
                let dy = f32::from(delta.y);
                if dy.abs() > 0.01 {
                    app.scroll_tab_panel(dy, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .flex_none()
                    .child(search_box)
                    .child(
                        div()
                            .px(px(4.))
                            .text_color(rgb(p.text_secondary))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Pestañas abiertas"),
                    ),
            )
            .child(list_content)
            .child(new_tab);
        let backdrop = div()
            .id("tab-panel-backdrop")
            .absolute()
            .top(px(TITLEBAR_H))
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.close_tab_panel(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.close_tab_panel(cx);
                }),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(backdrop)
            .child(panel_el)
            .into_any_element()
    }

    fn render_menus(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let viewport = window.viewport_size();
        let max_h = (f32::from(viewport.height) - 8.0).max(120.0);
        let mut out: Vec<AnyElement> = Vec::new();
        let mut root_layout: Option<MenuLayout> = None;
        for (mi, menu) in self.menus.iter().enumerate() {
            let top = menu_has_top_row(menu);
            let (width, height) = menu_size(menu);
            let eff_h = height.min(max_h);
            let (pos, menu_x, menu_y) = if mi == 0 {
                let pos = menu.resolved_position(viewport, size(px(width), px(eff_h)));
                (pos, f32::from(pos.x), f32::from(pos.y))
            } else if let Some(root) = &root_layout {
                let parent_top = menu
                    .parent_ix
                    .and_then(|pix| {
                        root.item_tops
                            .iter()
                            .find(|(ix, _)| *ix == pix)
                            .map(|(_, top)| *top)
                    })
                    .unwrap_or(root.y);
                let (x, y) = submenu_position(
                    root.x,
                    root.width,
                    width,
                    parent_top,
                    eff_h,
                    f32::from(viewport.width),
                    f32::from(viewport.height),
                );
                (point(px(x), px(y)), x, y)
            } else {
                let pos = menu.resolved_position(viewport, size(px(width), px(eff_h)));
                (pos, f32::from(pos.x), f32::from(pos.y))
            };
            let mut children: Vec<AnyElement> = Vec::new();
            let mut item_tops: Vec<(usize, f32)> = Vec::new();
            let mut item_top = menu_y + MENU_PAD + if top { MENU_TOP_ROW_H } else { 0.0 };
            if top {
                let mut row = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(56.))
                    .my(px(2.))
                    .px(px(4.));
                for (ix, item) in menu.items.iter().enumerate() {
                    if !is_quick_action(&item.action) {
                        continue;
                    }
                    let Some((icon_name, label)) = quick_action_meta(&item.action) else {
                        continue;
                    };
                    let enabled = item.enabled;
                    let act = Some(item.action.clone());
                    let quick_highlighted = menu.highlight == Some(ix) && enabled;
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
                        .when(quick_highlighted, |el| el.bg(rgb(p.bg_menu_hover)))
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
                                    this.close_menus(cx);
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
                let has_submenu = item.submenu.is_some();
                let anchor = MenuAnchor {
                    left: px(menu_x),
                    right: px(menu_x + width),
                    bottom: px(item_top - 4.0),
                    align_right: false,
                };
                let mut row = div()
                    .id(("menu-item", mi * 1024 + ix))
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
                if mi == 0 {
                    row = row.on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                        if *hovered {
                            this.menu_hover(ix, Some(anchor), cx);
                        } else {
                            this.menu_unhover(ix, cx);
                        }
                    }));
                }
                if enabled {
                    row = row
                        .cursor_pointer()
                        .active(|s| s.bg(rgb(p.bg_menu_pressed)));
                    if menu.highlight.is_none() {
                        row = row.hover(|s| s.bg(rgb(p.bg_menu_hover)));
                    }
                    if mi == 0 {
                        if has_submenu {
                            row = row.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_submenu(ix, anchor, cx);
                                }),
                            );
                        } else {
                            row = row.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_menus(cx);
                                    this.perform_action(action.clone(), window, cx);
                                }),
                            );
                        }
                    } else {
                        row = row.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_menus(cx);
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
                item_tops.push((ix, item_top));
                item_top += MENU_ITEM_H;
            }
            if mi == 0 {
                root_layout = Some(MenuLayout {
                    x: menu_x,
                    y: menu_y,
                    width,
                    item_tops,
                });
            }
            let scrollable = height > max_h;
            let inner = div()
                .id(("menu-scroll", mi))
                .flex()
                .flex_col()
                .when(scrollable, |el| {
                    el.max_h(px((eff_h - MENU_PAD * 2.0).max(40.0)))
                        .overflow_y_scroll()
                })
                .children(children);
            out.push(
                div()
                    .id(("context-menu", mi))
                    .absolute()
                    .left(pos.x)
                    .top(pos.y)
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .occlude()
                    .py(px(MENU_PAD))
                    .bg(rgb(p.bg_menu))
                    .border_1()
                    .border_color(rgb(p.border_menu))
                    .rounded(px(8.))
                    .shadow(menu_shadow(p))
                    .child(inner)
                    .into_any_element(),
            );
        }
        out
    }

    fn render_settings(&self, viewport_h: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let s = &self.settings;
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            dialog_header(
                p,
                "Configuración",
                "settings-close-x",
                cx.listener(|this, _, _, cx| this.close_settings(cx)),
            )
            .into_any_element(),
        );
        let mut body: Vec<AnyElement> = Vec::new();
        body.push(settings_section_title(p, "Apariencia").into_any_element());
        let mut theme_controls = div().flex().items_center().gap(px(4.));
        for (ix, choice) in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
            .into_iter()
            .enumerate()
        {
            theme_controls = theme_controls.child(settings_segment(
                p,
                ("theme-seg", ix),
                choice.label(),
                s.theme == choice,
                cx.listener(move |this, _, _, cx| this.set_theme_choice(choice, cx)),
            ));
        }
        body.push(settings_row(p, "Tema", theme_controls).into_any_element());
        let icon_track_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let icon_track_cell = icon_track_bounds.clone();
        let icon_drag_bounds = icon_track_bounds.clone();
        let icon_size = s.icon_size.clamp(ICON_SIZE_MIN, ICON_SIZE_MAX);
        let icon_ratio =
            ((icon_size - ICON_SIZE_MIN) / (ICON_SIZE_MAX - ICON_SIZE_MIN)).clamp(0.0, 1.0);
        let icon_slider = div()
            .id("settings-icon-slider")
            .relative()
            .flex()
            .items_center()
            .w(px(SLIDER_W))
            .h(px(20.))
            .flex_none()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let b = icon_track_cell.get();
                    let left = f32::from(b.origin.x);
                    let w = f32::from(b.size.width).max(1.0);
                    let r = ((f32::from(event.position.x) - left) / w).clamp(0.0, 1.0);
                    this.set_icon_size(ICON_SIZE_MIN + r * (ICON_SIZE_MAX - ICON_SIZE_MIN), cx);
                }),
            )
            .child(bounds_probe(icon_track_bounds))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(rgb(p.border_strong)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w(px(SLIDER_W * icon_ratio))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(rgb(p.accent_fill)),
            )
            .child(
                div()
                    .id("settings-icon-thumb")
                    .absolute()
                    .left(px((SLIDER_W * icon_ratio - 7.0).clamp(0.0, SLIDER_W - 14.0)))
                    .size(px(14.))
                    .rounded(px(7.))
                    .bg(rgb(p.accent_fill))
                    .border_2()
                    .border_color(rgb(p.bg_menu))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.accent_fill_hover)))
                    .active(|s| s.bg(rgb(p.accent_fill_pressed)))
                    .on_drag(
                        SliderDrag {
                            bounds: icon_drag_bounds,
                            kind: SliderKind::IconSize,
                        },
                        |_, _, _, cx| cx.new(|_| EmptyView),
                    ),
            );
        body.push(
            settings_row(
                p,
                "Tamaño de iconos",
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_slider)
                    .child(
                        div()
                            .w(px(44.))
                            .text_right()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(format!("{} px", icon_size.round() as i32)),
                    ),
            )
            .into_any_element(),
        );
        body.push(settings_section_title(p, "Navegación").into_any_element());
        body.push(
            settings_row(
                p,
                "Mostrar archivos ocultos",
                settings_toggle(
                    p,
                    "set-hidden",
                    s.show_hidden,
                    cx.listener(|this, _, _, cx| {
                        let value = !this.settings.show_hidden;
                        this.set_show_hidden(value, cx);
                    }),
                ),
            )
            .into_any_element(),
        );
        body.push(
            settings_row(
                p,
                "Mostrar extensiones",
                settings_toggle(
                    p,
                    "set-extensions",
                    s.show_extensions,
                    cx.listener(|this, _, _, cx| {
                        let value = !this.settings.show_extensions;
                        this.set_show_extensions(value, cx);
                    }),
                ),
            )
            .into_any_element(),
        );
        body.push(
            settings_row(
                p,
                "Carpetas primero",
                settings_toggle(
                    p,
                    "set-folders-first",
                    s.folders_first,
                    cx.listener(|this, _, _, cx| {
                        let value = !this.settings.folders_first;
                        this.set_folders_first(value, cx);
                    }),
                ),
            )
            .into_any_element(),
        );
        let mut view_controls = div().flex().items_center().gap(px(4.));
        for (ix, mode) in ViewMode::ALL.iter().enumerate() {
            view_controls = view_controls.child(settings_segment(
                p,
                ("view-seg", ix),
                mode.label(),
                s.default_view == *mode,
                cx.listener(move |this, _, _, cx| this.set_default_view(*mode, cx)),
            ));
        }
        body.push(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .py(px(6.))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.text))
                        .child("Vista predeterminada"),
                )
                .child(view_controls)
                .into_any_element(),
        );
        body.push(settings_section_title(p, "Paneles").into_any_element());
        let track_bounds: BoundsCell = Rc::new(Cell::new(Bounds::default()));
        let track_cell = track_bounds.clone();
        let drag_bounds = track_bounds.clone();
        let width = s.sidebar_width.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
        let ratio = ((width - SIDEBAR_MIN_W) / (SIDEBAR_MAX_W - SIDEBAR_MIN_W)).clamp(0.0, 1.0);
        let slider = div()
            .id("settings-sidebar-slider")
            .relative()
            .flex()
            .items_center()
            .w(px(SLIDER_W))
            .h(px(20.))
            .flex_none()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let b = track_cell.get();
                    let left = f32::from(b.origin.x);
                    let w = f32::from(b.size.width).max(1.0);
                    let r = ((f32::from(event.position.x) - left) / w).clamp(0.0, 1.0);
                    this.set_sidebar_width(SIDEBAR_MIN_W + r * (SIDEBAR_MAX_W - SIDEBAR_MIN_W), cx);
                }),
            )
            .child(bounds_probe(track_bounds))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(rgb(p.border_strong)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w(px(SLIDER_W * ratio))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(rgb(p.accent_fill)),
            )
            .child(
                div()
                    .id("settings-sidebar-thumb")
                    .absolute()
                    .left(px((SLIDER_W * ratio - 7.0).clamp(0.0, SLIDER_W - 14.0)))
                    .size(px(14.))
                    .rounded(px(7.))
                    .bg(rgb(p.accent_fill))
                    .border_2()
                    .border_color(rgb(p.bg_menu))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.accent_fill_hover)))
                    .active(|s| s.bg(rgb(p.accent_fill_pressed)))
                    .on_drag(
                        SliderDrag {
                            bounds: drag_bounds,
                            kind: SliderKind::SidebarWidth,
                        },
                        |_, _, _, cx| cx.new(|_| EmptyView),
                    ),
            );
        body.push(
            settings_row(
                p,
                "Ancho de la barra lateral",
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(slider)
                    .child(
                        div()
                            .w(px(44.))
                            .text_right()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(format!("{} px", width.round() as i32)),
                    ),
            )
            .into_any_element(),
        );
        body.push(
            settings_row(
                p,
                "Barra lateral contraída",
                settings_toggle(
                    p,
                    "set-collapsed",
                    s.sidebar_collapsed,
                    cx.listener(|this, _, _, cx| this.toggle_sidebar_collapsed(cx)),
                ),
            )
            .into_any_element(),
        );
        body.push(settings_section_title(p, "Vistas previas").into_any_element());
        body.push(
            settings_row(
                p,
                "Miniaturas de imágenes",
                settings_toggle(
                    p,
                    "set-previews",
                    s.previews,
                    cx.listener(|this, _, _, cx| {
                        let value = !this.settings.previews;
                        this.set_previews_enabled(value, cx);
                    }),
                ),
            )
            .into_any_element(),
        );
        body.push(settings_section_title(p, "Sistema").into_any_element());
        body.push(
            settings_row(
                p,
                "Explorador de archivos predeterminado",
                settings_toggle(
                    p,
                    "set-default-explorer",
                    s.default_explorer,
                    cx.listener(|this, _, _, cx| this.toggle_default_explorer(cx)),
                ),
            )
            .into_any_element(),
        );
        body.push(
            div()
                .pb(px(6.))
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child("Abre las carpetas con este explorador en lugar de la aplicación actual.")
                .into_any_element(),
        );
        if let Some(error) = self.default_explorer_error.as_ref() {
            body.push(
                div()
                    .id("default-explorer-error")
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .pb(px(6.))
                    .text_xs()
                    .text_color(rgb(p.danger))
                    .child(icon("error_circle", 14., p.danger))
                    .child(div().flex_1().min_w_0().child(error.clone()))
                    .into_any_element(),
            );
        }
        children.push(
            div()
                .id("settings-body")
                .flex()
                .flex_col()
                .px(px(16.))
                .pb(px(8.))
                .max_h(px((viewport_h - 112.0).max(160.0)))
                .overflow_y_scroll()
                .children(body)
                .into_any_element(),
        );
        children.push(
            div()
                .flex()
                .items_center()
                .justify_end()
                .px(px(16.))
                .py(px(12.))
                .child(dialog_button(
                    p,
                    "settings-close",
                    "Cerrar",
                    DialogButtonKind::Primary,
                    true,
                    cx.listener(|this, _, _, cx| this.close_settings(cx)),
                ))
                .into_any_element(),
        );
        overlay(
            "settings-overlay",
            p,
            dialog_shell(p, "settings-dialog", SETTINGS_W, children),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_settings(cx);
            }),
        )
    }
}

impl Render for FileManagerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview_target = if self.preview_pane {
            let tab = self.tab();
            tab.visible
                .iter()
                .filter_map(|&ix| {
                    let entry = &tab.entries[ix];
                    if tab.selected.contains(&entry.path) {
                        Some(entry.path.clone())
                    } else {
                        None
                    }
                })
                .next()
        } else {
            None
        };
        self.request_preview(preview_target.as_deref(), cx);
        let app_weak = cx.entity().downgrade();
        let titlebar_view = keyed_view(window, cx, "titlebar-view", {
            let weak = app_weak.clone();
            move || TitlebarView { app: weak }
        });
        let addressbar_view = keyed_view(window, cx, "addressbar-view", {
            let weak = app_weak.clone();
            move || AddressbarView { app: weak }
        });
        let sidebar_view = keyed_view(window, cx, "sidebar-view", {
            let weak = app_weak.clone();
            move || SidebarView { app: weak }
        });
        let statusbar_view = keyed_view(window, cx, "statusbar-view", {
            let weak = app_weak.clone();
            move || StatusbarView { app: weak }
        });
        let p = self.palette;
        let viewport_h = f32::from(window.viewport_size().height);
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
            .on_modifiers_changed(cx.listener(|_, _, window, cx| {
                if cx.has_active_drag() {
                    window.refresh();
                }
            }))
            .on_drag_move::<SidebarDrag>(cx.listener(
                |this, event: &DragMoveEvent<SidebarDrag>, _, cx| {
                    let x = f32::from(event.event.position.x);
                    let width = x.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
                    if (width - this.settings.sidebar_width).abs() >= 1.0 {
                        this.set_sidebar_width(width, cx);
                    }
                },
            ))
            .on_drag_move::<SliderDrag>(cx.listener(
                |this, event: &DragMoveEvent<SliderDrag>, _, cx| {
                    let drag = event.drag(cx);
                    let b = drag.bounds.get();
                    let left = f32::from(b.origin.x);
                    let w = f32::from(b.size.width).max(1.0);
                    let r = ((f32::from(event.event.position.x) - left) / w).clamp(0.0, 1.0);
                    match drag.kind {
                        SliderKind::SidebarWidth => {
                            let width = SIDEBAR_MIN_W + r * (SIDEBAR_MAX_W - SIDEBAR_MIN_W);
                            if (width - this.settings.sidebar_width).abs() >= 1.0 {
                                this.set_sidebar_width(width, cx);
                            }
                        }
                        SliderKind::IconSize => {
                            let size = ICON_SIZE_MIN + r * (ICON_SIZE_MAX - ICON_SIZE_MIN);
                            if (size - this.settings.icon_size).abs() >= 1.0 {
                                this.set_icon_size(size, cx);
                            }
                        }
                    }
                },
            ))
            .on_drag_move::<TabDrag>(cx.listener(|this, event: &DragMoveEvent<TabDrag>, _, cx| {
                let target = tab_drop_target(&this.tab_bounds.borrow(), event.event.position);
                if this.tab_drag_target != target {
                    this.tab_drag_target = target;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.tab_drag_target.is_some() && !cx.has_active_drag() {
                    this.tab_drag_target = None;
                    cx.notify();
                }
                this.path_edit_mouse_drag(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.path_edit_mouse_up(cx)),
            )
            .on_drag_move::<ColumnDrag>(cx.listener(
                |this, event: &DragMoveEvent<ColumnDrag>, _, cx| {
                    let x = f32::from(event.event.position.x);
                    this.update_column_resize(x, cx);
                },
            ))
            .on_drag_move::<HScrollDrag>(cx.listener(
                |this, event: &DragMoveEvent<HScrollDrag>, _, cx| {
                    let drag = event.drag(cx);
                    let b = drag.bounds.get();
                    let left = f32::from(b.origin.x);
                    let width = f32::from(b.size.width).max(1.0);
                    let travel = (width - drag.thumb_w).max(0.0);
                    if travel <= 0.0 || drag.max_scroll <= 0.0 {
                        return;
                    }
                    let x = f32::from(event.event.position.x) - left - drag.grab.get();
                    let ratio = (x / travel).clamp(0.0, 1.0);
                    let target = ratio * drag.max_scroll;
                    this.set_h_scroll(target, cx);
                },
            ))
            .on_drag_move::<TabPanelScrollDrag>(cx.listener(
                |this, event: &DragMoveEvent<TabPanelScrollDrag>, _, cx| {
                    let drag = event.drag(cx);
                    let b = drag.bounds.get();
                    let top = f32::from(b.origin.y) + 4.0;
                    let track_h = (f32::from(b.size.height) - 8.0).max(0.0);
                    let travel = (track_h - drag.thumb_h).max(0.0);
                    if travel <= 0.0 || drag.max_scroll <= 0.0 {
                        return;
                    }
                    let y = f32::from(event.event.position.y) - top - drag.grab.get();
                    let ratio = (y / travel).clamp(0.0, 1.0);
                    let target = ratio * drag.max_scroll;
                    this.set_tab_panel_scroll(target, cx);
                },
            ))
            .font_family("Selawik")
            .text_xs()
            .text_color(rgb(p.text))
            .child(titlebar_view)
            .child(addressbar_view)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(sidebar_view)
                    .child(self.render_content(window, cx)),
            )
            .when_some(self.picker.as_ref(), |el, _| {
                el.child(self.render_picker_bar(cx))
            })
            .child(statusbar_view)
            .when(!self.type_ahead.is_empty(), |el| {
                el.child(self.render_quick_search())
            })
            .when_some(self.properties.as_ref(), |el, props| {
                el.child(self.render_properties(props, viewport_h, cx))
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
            .when_some(self.pattern_dialog.as_ref(), |el, dialog| {
                el.child(self.render_pattern_dialog(dialog, cx))
            })
            .when_some(self.bulk_rename.as_ref(), |el, dialog| {
                el.child(self.render_bulk_rename(dialog, cx))
            })
            .when(self.settings_open, |el| {
                el.child(self.render_settings(viewport_h, cx))
            })
            .when(self.tab_panel.is_some(), |el| {
                el.child(self.render_tab_panel(window, cx))
            })
            .when(
                self.path_edit.as_ref().is_some_and(|edit| {
                    edit.completion
                        .as_ref()
                        .is_some_and(|completion| !completion.suggestions.is_empty())
                }),
                |el| el.child(self.render_path_completion(window, cx)),
            )
            .when(!self.menus.is_empty(), |el| {
                el.child(
                    div()
                        .id("menu-overlay")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if *hovered {
                                this.menu_pointer_left(cx);
                            }
                        }))
                        .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| {
                            this.menu_pointer_left(cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_menus(cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_menus(cx);
                            }),
                        ),
                )
                .children(self.render_menus(window, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn breadcrumb_plan_keeps_first_and_current_visible() {
        let widths = [80.0, 70.0, 90.0];
        let plan = plan_breadcrumbs(&widths, 500.0);
        assert_eq!(plan.visible, vec![Some(0), Some(1), Some(2)]);
        assert!(plan.hidden.is_empty());

        let deep: Vec<f32> = (0..9).map(|_| 80.0).collect();
        let plan = plan_breadcrumbs(&deep, 320.0);
        assert_eq!(plan.visible.first(), Some(&Some(0)));
        assert_eq!(plan.visible.last(), Some(&Some(8)));
        assert!(plan.visible.contains(&None));
        assert!(!plan.hidden.is_empty());
        assert!(plan.hidden.iter().all(|&i| i > 0 && i < 8));
        for &i in &plan.hidden {
            assert!(!plan.visible.contains(&Some(i)));
        }
    }

    #[::core::prelude::v1::test]
    fn breadcrumb_plan_keeps_trailing_ancestors_that_fit() {
        let widths = [60.0, 50.0, 50.0, 50.0, 50.0, 50.0, 60.0];
        let plan = plan_breadcrumbs(&widths, 350.0);
        assert_eq!(plan.visible, vec![Some(0), None, Some(4), Some(5), Some(6)]);
        assert_eq!(plan.hidden, vec![1, 2, 3]);

        let two = [500.0, 500.0];
        let plan = plan_breadcrumbs(&two, 120.0);
        assert_eq!(plan.visible, vec![Some(0), Some(1)]);
        assert!(plan.hidden.is_empty());
    }

    #[::core::prelude::v1::test]
    fn crumb_labels_truncate_to_available_width() {
        assert_eq!(
            truncate_crumb_label("CarpetaActualMuyLarga", 100.0, false),
            "CarpetaAct…"
        );
        assert_eq!(truncate_crumb_label("Corta", 100.0, false), "Corta");
        assert_eq!(
            truncate_crumb_label("CarpetaActualMuyLarga", 200.0, true),
            "CarpetaActualMuyLarga"
        );
    }

    #[::core::prelude::v1::test]
    fn text_window_scrolls_around_cursor_and_clamps_selection() {
        let text: String = "a".repeat(200) + "Z";
        let (visible, cursor, selection) = text_window(&text, text.len(), None, 20);
        assert_eq!(visible.chars().count(), 20);
        assert!(visible.ends_with('Z'));
        assert_eq!(cursor, 20);
        assert_eq!(selection, None);

        let (visible, cursor, selection) = text_window(&text, 100, None, 20);
        assert_eq!(visible.chars().count(), 20);
        assert_eq!(cursor, 10);
        assert_eq!(selection, None);

        let (visible, cursor, selection) =
            text_window(&text, text.len(), Some((0, text.len())), 20);
        assert_eq!(visible.chars().count(), 20);
        assert_eq!(cursor, 20);
        assert_eq!(selection, Some((0, 20)));

        let (visible, cursor, selection) = text_window("hola", 2, Some((1, 3)), 10);
        assert_eq!(visible, "hola");
        assert_eq!(cursor, 2);
        assert_eq!(selection, Some((1, 3)));
    }

    #[::core::prelude::v1::test]
    fn submenu_position_flips_left_and_clamps_vertically() {
        let (x, y) = submenu_position(100.0, 200.0, 220.0, 80.0, 180.0, 1000.0, 600.0);
        assert_eq!(x, 300.0);
        assert_eq!(y, 80.0);

        let (x, y) = submenu_position(700.0, 240.0, 220.0, 80.0, 180.0, 1000.0, 600.0);
        assert_eq!(x, 480.0);
        assert_eq!(y, 80.0);

        let (_, y) = submenu_position(100.0, 200.0, 220.0, 560.0, 180.0, 1000.0, 600.0);
        assert_eq!(y, 416.0);
        let (_, y) = submenu_position(100.0, 200.0, 220.0, -30.0, 180.0, 1000.0, 600.0);
        assert_eq!(y, 4.0);

        let (x, _) = submenu_position(30.0, 300.0, 300.0, 40.0, 180.0, 500.0, 600.0);
        assert_eq!(x, 196.0);
    }

    #[::core::prelude::v1::test]
    fn rename_char_width_matches_selawik_metrics() {
        let width: f32 = "archivo_001.txt".chars().map(rename_char_width).sum();
        assert!(width > 88.0 && width < 96.0, "width={width}");
        let (visible, _, _, _, _) = rename_text_window("archivo_001.txt", 9, Some((0, 9)), 116.0);
        assert_eq!(visible, "archivo_001.txt");
    }

    #[::core::prelude::v1::test]
    fn rename_text_window_keeps_caret_and_tail_visible() {
        let text = "nombre_de_archivo_muy_largo.txt";
        let width = 90.0;
        let (visible, cursor, selection, start, end) =
            rename_text_window(text, text.len(), None, width);
        assert_eq!(end, text.len());
        assert!(start > 0);
        assert_eq!(&text[start..end], visible);
        assert!(visible.ends_with("largo.txt"));
        assert_eq!(cursor, visible.len());
        assert_eq!(selection, None);
        let visible_width: f32 = visible.chars().map(rename_char_width).sum();
        assert!(visible_width + 1.0 <= width);

        for (cursor_byte, _) in text.char_indices() {
            let (visible, cursor, _, start, end) =
                rename_text_window(text, cursor_byte, None, width);
            assert_eq!(&text[start..end], visible);
            assert!(cursor <= visible.len());
            assert!(text[start..].starts_with(&visible[..cursor]));
            assert!(text[..end].ends_with(&visible[cursor..]));
            assert_eq!(start + cursor, cursor_byte);
            let visible_width: f32 = visible.chars().map(rename_char_width).sum();
            assert!(visible_width + 1.0 <= width);
        }

        let (visible, cursor, selection, _, _) =
            rename_text_window(text, text.len(), Some((0, text.len())), width);
        assert_eq!(cursor, visible.len());
        assert_eq!(selection, Some((0, visible.len())));

        let (visible, cursor, selection, start, end) =
            rename_text_window("hola", 2, Some((1, 3)), 200.0);
        assert_eq!(visible, "hola");
        assert_eq!(cursor, 2);
        assert_eq!(selection, Some((1, 3)));
        assert_eq!((start, end), (0, 4));
    }

    #[::core::prelude::v1::test]
    fn rename_text_window_fills_width_near_end() {
        let text = "nombre_de_archivo_muy_largo.txt";
        let width = 90.0;
        for back in 1..=4 {
            let cursor = text
                .char_indices()
                .nth(text.chars().count() - back)
                .unwrap()
                .0;
            let (visible, _, _, start, end) = rename_text_window(text, cursor, None, width);
            assert_eq!(end, text.len());
            assert_eq!(&text[start..end], visible);
            let visible_width: f32 = visible.chars().map(rename_char_width).sum();
            assert!(
                visible_width >= width - 16.0,
                "back={back} width={visible_width} visible={visible}"
            );
            assert!(visible_width + 1.0 <= width);
        }
    }

    #[::core::prelude::v1::test]
    fn rename_layout_wraps_long_names_by_words_and_chars() {
        let lines = rename_layout("Nueva carpeta (2)", 81.69, RENAME_ICON_TEXT_SIZE);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start, 0);
        assert_eq!(lines[0].end, 14);
        assert_eq!(lines[1].start, 14);
        assert_eq!(lines[1].end, 17);
        let width_of = |line: &RenameLine| -> f32 {
            "Nueva carpeta (2)"[line.start..line.end]
                .chars()
                .map(|ch| rename_char_width_sized(ch, RENAME_ICON_TEXT_SIZE))
                .sum()
        };
        for line in &lines {
            assert!(width_of(line) <= 81.69);
        }
        let long = "nombre_de_archivo_muy_largo_sin_espacios_para_probar_el_corte";
        let wrapped = rename_layout(long, 81.69, RENAME_ICON_TEXT_SIZE);
        assert!(wrapped.len() >= 4);
        assert_eq!(wrapped.first().unwrap().start, 0);
        assert_eq!(wrapped.last().unwrap().end, long.len());
        for pair in wrapped.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        for line in &wrapped {
            let line_width: f32 = long[line.start..line.end]
                .chars()
                .map(|ch| rename_char_width_sized(ch, RENAME_ICON_TEXT_SIZE))
                .sum();
            assert!(line_width <= 81.69, "line width={line_width}");
        }
        let empty = rename_layout("", 81.69, RENAME_ICON_TEXT_SIZE);
        assert_eq!(empty.len(), 1);
        assert_eq!((empty[0].start, empty[0].end), (0, 0));
        let short = rename_layout("hola", 200.0, RENAME_ICON_TEXT_SIZE);
        assert_eq!(short.len(), 1);
        assert_eq!((short[0].start, short[0].end), (0, 4));
    }

    #[::core::prelude::v1::test]
    fn icon_glyph_shrinks_so_rename_box_stays_inside_cell() {
        let glyph = 85.69;
        let inner_h = glyph + 36.0;
        for lines in 1..=RENAME_ICON_MAX_LINES {
            let field_h = lines as f32 * RENAME_ICON_LINE_HEIGHT + 2.0 * RENAME_ICON_PAD_Y + 2.0;
            let fitted = icon_glyph_with_rename(glyph, inner_h, field_h);
            assert!(fitted >= 32.0);
            assert!(fitted + field_h + 4.0 <= inner_h + 0.01);
        }
        assert_eq!(icon_glyph_with_rename(glyph, inner_h, 21.0), glyph);
    }

    #[::core::prelude::v1::test]
    fn rename_byte_at_x_maps_clicks_to_char_boundaries() {
        let text = "hola mundo";
        assert_eq!(rename_byte_at_x(text, 0, text.len(), -5.0), 0);
        assert_eq!(rename_byte_at_x(text, 0, text.len(), 0.0), 0);
        assert_eq!(rename_byte_at_x(text, 0, text.len(), 1000.0), text.len());
        let h_width = rename_char_width('h');
        assert_eq!(rename_byte_at_x(text, 0, text.len(), h_width * 0.2), 0);
        assert_eq!(rename_byte_at_x(text, 0, text.len(), h_width * 0.8), 1);
        let scrolled_start = 5;
        let scrolled_end = text.len();
        assert_eq!(
            rename_byte_at_x(text, scrolled_start, scrolled_end, -10.0),
            scrolled_start
        );
        let multibyte = "niño";
        let bytes: Vec<usize> = multibyte.char_indices().map(|(byte, _)| byte).collect();
        let width: f32 = multibyte.chars().map(rename_char_width).sum();
        assert_eq!(
            rename_byte_at_x(multibyte, 0, multibyte.len(), width),
            multibyte.len()
        );
        for &byte in &bytes {
            assert!(multibyte.is_char_boundary(byte));
        }
    }
}
