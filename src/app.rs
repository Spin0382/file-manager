use crate::archive::{self, ArchiveFormat};
use crate::bulk_rename;
use crate::dbus::{PickerKind, PickerRequest, PickerResult};
use crate::defaults;
use crate::file_kind;
use crate::fs::{self, Entry, SortKey};
use crate::openwith::{self, AppEntry};
use crate::ops;
use crate::path_completion::{self, PathCompletion};
use crate::places::{self, Place, PlaceKind};
use crate::props;
use crate::search::{self, SearchOptions, SearchScope};
use crate::select_pattern;
use crate::templates;
use crate::theme::{self, Palette, ThemeMode};
use crate::thumbs;
use crate::uca::{self, UcaAction};
use crate::zoom::{self, ZoomAction};
use gpui::prelude::*;
use gpui::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    LargeIcons,
    MediumIcons,
    SmallIcons,
    List,
    Details,
}

impl ViewMode {
    pub const ALL: [ViewMode; 5] = [
        ViewMode::LargeIcons,
        ViewMode::MediumIcons,
        ViewMode::SmallIcons,
        ViewMode::List,
        ViewMode::Details,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::LargeIcons => "Iconos grandes",
            ViewMode::MediumIcons => "Iconos medianos",
            ViewMode::SmallIcons => "Iconos pequeños",
            ViewMode::List => "Lista",
            ViewMode::Details => "Detalles",
        }
    }

    pub fn is_icons(self) -> bool {
        matches!(
            self,
            ViewMode::LargeIcons | ViewMode::MediumIcons | ViewMode::SmallIcons
        )
    }

    /// Canonical cell size (width, height) used by the scroll math in this module.
    /// The UI should lay out icon views on this grid and list/details rows at this height.
    pub fn cell_size(self) -> (f32, f32) {
        match self {
            ViewMode::LargeIcons => (120.0, 132.0),
            ViewMode::MediumIcons => (96.0, 100.0),
            ViewMode::SmallIcons => (80.0, 84.0),
            ViewMode::List => (240.0, 24.0),
            ViewMode::Details => (0.0, ROW_HEIGHT),
        }
    }

    #[allow(dead_code)]
    pub fn row_height(self) -> f32 {
        self.cell_size().1
    }

    #[allow(dead_code)]
    pub fn columns(self, viewport_width: f32) -> usize {
        if !self.is_icons() {
            return 1;
        }
        let (width, _) = self.cell_size();
        ((viewport_width / width).floor() as usize).max(1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::System => "Sistema",
            ThemeChoice::Light => "Claro",
            ThemeChoice::Dark => "Oscuro",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system" | "sistema" => Some(ThemeChoice::System),
            "light" | "claro" => Some(ThemeChoice::Light),
            "dark" | "oscuro" => Some(ThemeChoice::Dark),
            _ => None,
        }
    }
}

pub const SIDEBAR_MIN_WIDTH: f32 = 160.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 360.0;
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 240.0;
pub const ICON_SIZE_MIN: f32 = 48.0;
pub const ICON_SIZE_MAX: f32 = 160.0;
pub const ICON_SIZE_DEFAULT: f32 = 96.0;
const FOLDER_CACHE_LIMIT: usize = 8;
const THUMB_CACHE_LIMIT: usize = 32;
const THUMB_NOTIFY_INTERVAL: Duration = Duration::from_millis(40);

#[derive(Clone, Debug)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub folders_first: bool,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub default_view: ViewMode,
    pub previews: bool,
    pub sidebar_width: f32,
    pub sidebar_collapsed: bool,
    pub icon_size: f32,
    pub default_explorer: bool,
    pub previous_explorer: String,
    pub details_pane: bool,
    pub preview_pane: bool,
    pub search_scope: SearchScope,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            show_hidden: false,
            show_extensions: true,
            folders_first: true,
            sort_key: SortKey::Name,
            sort_asc: true,
            default_view: ViewMode::Details,
            previews: true,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            sidebar_collapsed: false,
            icon_size: ICON_SIZE_DEFAULT,
            default_explorer: false,
            previous_explorer: String::new(),
            details_pane: false,
            preview_pane: false,
            search_scope: SearchScope::CurrentFolder,
        }
    }
}

#[derive(Clone)]
pub enum ThumbState {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub path: PathBuf,
    pub selected: HashSet<PathBuf>,
    pub scroll_offset: f32,
    pub focus: Option<PathBuf>,
}

impl HistoryEntry {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            selected: HashSet::new(),
            scroll_offset: 0.0,
            focus: None,
        }
    }
}

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);

pub struct Tab {
    pub id: u64,
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    pub visible: Vec<usize>,
    pub selected: HashSet<PathBuf>,
    pub anchor: Option<usize>,
    pub focus: Option<usize>,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub folders_first: bool,
    pub filter: String,
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub view_mode: ViewMode,
    pub history: Vec<HistoryEntry>,
    pub history_pos: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub request: u64,
    pub list: ListState,
    pub list_key: Cell<Option<(usize, u32)>>,
    pub pending_reveal: Cell<Option<usize>>,
    pub restore_scroll: Cell<Option<f32>>,
    pub dir_mtime: Cell<Option<SystemTime>>,
    pub search_scope: SearchScope,
    pub searching: bool,
    pub search_loading: bool,
    pub search_truncated: bool,
    pub h_scroll: f32,
    search_request: u64,
    search_cancel: Option<Arc<AtomicBool>>,
    folder_entries: Option<Vec<Entry>>,
    pending_select: Option<HashSet<PathBuf>>,
    pending_focus: Option<PathBuf>,
    pending_scroll: Option<f32>,
    folder_cache: HashMap<PathBuf, Vec<Entry>>,
    folder_cache_order: VecDeque<PathBuf>,
}

impl Tab {
    pub fn new(path: PathBuf) -> Self {
        Self {
            id: NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed),
            path: path.clone(),
            entries: Vec::new(),
            visible: Vec::new(),
            selected: HashSet::new(),
            anchor: None,
            focus: None,
            sort_key: SortKey::Name,
            sort_asc: true,
            folders_first: true,
            filter: String::new(),
            show_hidden: false,
            show_extensions: true,
            view_mode: ViewMode::Details,
            history: vec![HistoryEntry::new(path)],
            history_pos: 0,
            loading: true,
            error: None,
            request: 0,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            list_key: Cell::new(None),
            pending_reveal: Cell::new(None),
            restore_scroll: Cell::new(None),
            dir_mtime: Cell::new(None),
            search_scope: SearchScope::CurrentFolder,
            searching: false,
            search_loading: false,
            search_truncated: false,
            h_scroll: 0.0,
            search_request: 0,
            search_cancel: None,
            folder_entries: None,
            pending_select: None,
            pending_focus: None,
            pending_scroll: None,
            folder_cache: HashMap::new(),
            folder_cache_order: VecDeque::new(),
        }
    }

    fn cache_folder(&mut self, path: PathBuf, entries: Vec<Entry>) {
        if !self.folder_cache.contains_key(&path) {
            self.folder_cache_order.push_back(path.clone());
            while self.folder_cache_order.len() > FOLDER_CACHE_LIMIT {
                if let Some(old) = self.folder_cache_order.pop_front() {
                    self.folder_cache.remove(&old);
                }
            }
        }
        self.folder_cache.insert(path, entries);
    }

    fn remove_cached_folder(&mut self, path: &Path) {
        self.folder_cache.remove(path);
        if let Some(pos) = self.folder_cache_order.iter().position(|p| p == path) {
            self.folder_cache_order.remove(pos);
        }
    }

    fn selected_visible_index(&self) -> Option<usize> {
        self.visible
            .iter()
            .position(|&i| self.selected.contains(&self.entries[i].path))
    }

    fn cancel_search(&mut self) {
        if let Some(cancel) = self.search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.search_request += 1;
        self.search_loading = false;
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        if let Some(cancel) = self.search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn to_bgra(mut rgba: image::RgbaImage) -> image::RgbaImage {
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    rgba
}

pub const ROW_HEIGHT: f32 = 28.0;

pub(crate) const COL_NAME_MIN: f32 = 120.0;
pub(crate) const COL_NAME_MAX: f32 = 640.0;
pub(crate) const COL_LOCATION_DEFAULT: f32 = 200.0;
pub(crate) const COL_LOCATION_MIN: f32 = 100.0;
pub(crate) const COL_LOCATION_MAX: f32 = 640.0;
pub(crate) const COL_MODIFIED_DEFAULT: f32 = 150.0;
pub(crate) const COL_MODIFIED_MIN: f32 = 120.0;
pub(crate) const COL_MODIFIED_MAX: f32 = 360.0;
pub(crate) const COL_KIND_DEFAULT: f32 = 124.0;
pub(crate) const COL_KIND_MIN: f32 = 80.0;
pub(crate) const COL_KIND_MAX: f32 = 360.0;
pub(crate) const COL_SIZE_DEFAULT: f32 = 80.0;
pub(crate) const COL_SIZE_MIN: f32 = 70.0;
pub(crate) const COL_SIZE_MAX: f32 = 220.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnId {
    Name,
    Location,
    Modified,
    Kind,
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnWidths {
    pub name: Option<f32>,
    pub location: f32,
    pub modified: f32,
    pub kind: f32,
    pub size: f32,
}

impl Default for ColumnWidths {
    fn default() -> Self {
        Self {
            name: None,
            location: COL_LOCATION_DEFAULT,
            modified: COL_MODIFIED_DEFAULT,
            kind: COL_KIND_DEFAULT,
            size: COL_SIZE_DEFAULT,
        }
    }
}

pub(crate) fn column_bounds(column: ColumnId) -> (f32, f32) {
    match column {
        ColumnId::Name => (COL_NAME_MIN, COL_NAME_MAX),
        ColumnId::Location => (COL_LOCATION_MIN, COL_LOCATION_MAX),
        ColumnId::Modified => (COL_MODIFIED_MIN, COL_MODIFIED_MAX),
        ColumnId::Kind => (COL_KIND_MIN, COL_KIND_MAX),
        ColumnId::Size => (COL_SIZE_MIN, COL_SIZE_MAX),
    }
}

pub(crate) fn clamp_column_width(column: ColumnId, width: f32) -> f32 {
    let (min, max) = column_bounds(column);
    if width.is_finite() {
        width.clamp(min, max)
    } else {
        min
    }
}

impl ColumnWidths {
    pub fn set(&mut self, column: ColumnId, width: f32) {
        let width = clamp_column_width(column, width);
        match column {
            ColumnId::Name => self.name = Some(width),
            ColumnId::Location => self.location = width,
            ColumnId::Modified => self.modified = width,
            ColumnId::Kind => self.kind = width,
            ColumnId::Size => self.size = width,
        }
    }
}

const MARQUEE_EDGE: f32 = 24.0;
const MARQUEE_MIN_SPEED: f32 = 2.0;
const MARQUEE_MAX_SPEED: f32 = 20.0;
const MARQUEE_DRAG_THRESHOLD: f32 = 2.0;
pub(crate) const ICON_CELL_GAP_X: f32 = 16.0;
pub(crate) const ICON_CELL_GAP_Y: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub(crate) fn from_points(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self {
            left: x0.min(x1),
            top: y0.min(y1),
            right: x0.max(x1),
            bottom: y0.max(y1),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    #[cfg(test)]
    pub(crate) fn clamp_to(&self, width: f32, height: f32) -> Self {
        let width = width.max(0.0);
        let height = height.max(0.0);
        Self {
            left: self.left.clamp(0.0, width),
            top: self.top.clamp(0.0, height),
            right: self.right.clamp(0.0, width),
            bottom: self.bottom.clamp(0.0, height),
        }
    }

    pub(crate) fn intersects(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ListMetrics {
    pub view_mode: ViewMode,
    pub columns: usize,
    pub cell_w: f32,
    pub row_h: f32,
    pub offset: f32,
    pub count: usize,
}

impl ListMetrics {
    pub(crate) fn item_rect(&self, ix: usize) -> RectF {
        if self.view_mode.is_icons() {
            let columns = self.columns.max(1);
            let row = ix / columns;
            let col = ix % columns;
            let left = col as f32 * self.cell_w + ICON_CELL_GAP_X / 2.0;
            let top = row as f32 * self.row_h - self.offset + ICON_CELL_GAP_Y / 2.0;
            RectF {
                left,
                top,
                right: left + (self.cell_w - ICON_CELL_GAP_X).max(0.0),
                bottom: top + (self.row_h - ICON_CELL_GAP_Y).max(0.0),
            }
        } else {
            let top = ix as f32 * self.row_h - self.offset;
            RectF {
                left: 0.0,
                top,
                right: self.cell_w,
                bottom: top + self.row_h,
            }
        }
    }

    pub(crate) fn hit_indices(&self, rect: &RectF) -> Vec<usize> {
        if rect.is_empty()
            || self.count == 0
            || self.row_h <= 0.0
            || self.cell_w <= 0.0
            || self.columns == 0
        {
            return Vec::new();
        }
        let content_top = rect.top + self.offset;
        let content_bottom = rect.bottom + self.offset;
        if content_bottom <= 0.0 {
            return Vec::new();
        }
        let mut hits = Vec::new();
        if self.view_mode.is_icons() {
            let columns = self.columns;
            let first_row = (content_top.max(0.0) / self.row_h).floor() as usize;
            let last_row =
                ((content_bottom / self.row_h).ceil() as usize).min(self.count.div_ceil(columns));
            let first_col = (rect.left.max(0.0) / self.cell_w).floor() as usize;
            let last_col = ((rect.right.max(0.0) / self.cell_w).ceil() as usize).min(columns);
            for row in first_row..last_row {
                for col in first_col..last_col {
                    let ix = row * columns + col;
                    if ix >= self.count {
                        break;
                    }
                    if self.item_rect(ix).intersects(rect) {
                        hits.push(ix);
                    }
                }
            }
        } else {
            let first = (content_top.max(0.0) / self.row_h).floor() as usize;
            let last = ((content_bottom / self.row_h).ceil() as usize).min(self.count);
            for ix in first..last {
                if self.item_rect(ix).intersects(rect) {
                    hits.push(ix);
                }
            }
        }
        hits
    }
}

pub(crate) fn apply_marquee_hits(
    selected: &mut HashSet<PathBuf>,
    base: &HashSet<PathBuf>,
    previous: &mut HashSet<PathBuf>,
    hits: HashSet<PathBuf>,
) -> bool {
    let mut changed = false;
    for path in previous.difference(&hits) {
        if !base.contains(path) && selected.remove(path) {
            changed = true;
        }
    }
    for path in hits.difference(previous) {
        if selected.insert(path.clone()) {
            changed = true;
        }
    }
    *previous = hits;
    changed
}

pub(crate) fn can_drop_paths(paths: &[PathBuf], dest: &Path, copy: bool) -> bool {
    if paths.is_empty() || !dest.is_dir() {
        return false;
    }
    if paths.iter().any(|src| dest == src || dest.starts_with(src)) {
        return false;
    }
    if !copy && paths.iter().all(|src| src.parent() == Some(dest)) {
        return false;
    }
    true
}

pub(crate) fn can_drop_to_trash(paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }
    let trash = normalize_path(&places::trash_dir());
    !paths.iter().any(|src| {
        let src = normalize_path(src);
        src.starts_with(&trash) || trash.starts_with(&src)
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropTarget {
    Folder(PathBuf),
    Trash,
}

pub(crate) fn drop_target_allows(paths: &[PathBuf], target: &DropTarget, copy: bool) -> bool {
    match target {
        DropTarget::Folder(dest) => can_drop_paths(paths, dest, copy),
        DropTarget::Trash => can_drop_to_trash(paths),
    }
}

pub(crate) struct FileDrag {
    pub pressed: PathBuf,
    pub app: WeakEntity<FileManagerApp>,
    pub paths: Rc<OnceCell<Vec<PathBuf>>>,
}

impl FileDrag {
    pub(crate) fn new(pressed: PathBuf, app: WeakEntity<FileManagerApp>) -> Self {
        Self {
            pressed,
            app,
            paths: Rc::new(OnceCell::new()),
        }
    }
}

pub(crate) struct TabDrag {
    pub from: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct DragPreviewInfo {
    pub name: Option<String>,
    pub count: usize,
    pub icon: &'static str,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct MarqueeState {
    pub start_x: f32,
    pub start_y: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub start_cx: f32,
    pub start_cy: f32,
    pub base_selected: HashSet<PathBuf>,
    pub last_hits: HashSet<PathBuf>,
    pub paint_rect: Option<RectF>,
    pub moved: bool,
    pub focus_hit: Option<usize>,
}

#[derive(Clone, Debug)]
struct PendingClick {
    path: PathBuf,
    visible_ix: usize,
}

#[derive(Clone, Copy, Debug)]
struct ColumnDragStart {
    column: ColumnId,
    start_x: f32,
    start_width: f32,
}

fn scroll_to_index(tab: &mut Tab, index: usize) {
    tab.pending_reveal.set(Some(index));
}

fn reset_scroll(tab: &mut Tab) {
    tab.pending_reveal.set(None);
    tab.restore_scroll.set(None);
    tab.h_scroll = 0.0;
    tab.list.scroll_to(ListOffset::default());
}

fn apply_selection_move(tab: &mut Tab, next: usize, extend: bool) {
    let path = tab.entries[tab.visible[next]].path.clone();
    if extend {
        let anchor = tab.anchor.unwrap_or_else(|| tab.focus.unwrap_or(next));
        tab.anchor = Some(anchor);
        let (start, end) = if anchor <= next {
            (anchor, next)
        } else {
            (next, anchor)
        };
        let mut selected = HashSet::new();
        for i in start..=end {
            if let Some(&entry_ix) = tab.visible.get(i) {
                selected.insert(tab.entries[entry_ix].path.clone());
            }
        }
        tab.selected = selected;
    } else {
        tab.selected.clear();
        tab.selected.insert(path);
        tab.anchor = Some(next);
    }
    tab.focus = Some(next);
}

fn resync_focus(tab: &mut Tab) {
    let first = tab
        .visible
        .iter()
        .position(|&i| tab.selected.contains(&tab.entries[i].path));
    tab.focus = first;
    tab.anchor = first;
}

#[derive(Clone)]
pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

pub struct RenameState {
    pub path: PathBuf,
    pub text: String,
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub hidden_ext: Option<String>,
    pub view_start: Cell<usize>,
    pub view_end: Cell<usize>,
    pub text_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub drag_anchor: Option<usize>,
    pub text_size: f32,
    pub multiline: bool,
}

fn prev_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    if i == 0 {
        return 0;
    }
    i -= 1;
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    if i >= text.len() {
        return text.len();
    }
    i += 1;
    while !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn prev_word_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while i > 0 {
        let prev = prev_boundary(text, i);
        if !text[prev..i].chars().all(char::is_whitespace) {
            break;
        }
        i = prev;
    }
    while i > 0 {
        let prev = prev_boundary(text, i);
        if text[prev..i].chars().all(char::is_whitespace) {
            break;
        }
        i = prev;
    }
    i
}

fn next_word_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while i < text.len() {
        let next = next_boundary(text, i);
        if !text[i..next].chars().all(char::is_whitespace) {
            break;
        }
        i = next;
    }
    while i < text.len() {
        let next = next_boundary(text, i);
        if text[i..next].chars().all(char::is_whitespace) {
            break;
        }
        i = next;
    }
    i
}

fn rename_word_range(text: &str, index: usize) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let mut ix = index.min(text.len());
    while ix > 0 && !text.is_char_boundary(ix) {
        ix -= 1;
    }
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let at = if ix == text.len() {
        text.char_indices().last().map_or(0, |(byte, _)| byte)
    } else {
        ix
    };
    let ch = text[at..].chars().next().unwrap_or('\0');
    if !is_word(ch) {
        return (at, at + ch.len_utf8());
    }
    let mut start = at;
    while let Some((byte, prev)) = text[..start].char_indices().next_back() {
        if !is_word(prev) {
            break;
        }
        start = byte;
    }
    let mut end = at + ch.len_utf8();
    while end < text.len() {
        let next = text[end..].chars().next().unwrap_or('\0');
        if !is_word(next) {
            break;
        }
        end += next.len_utf8();
    }
    (start, end)
}

fn text_selected_range(text: &str, selection: Option<(usize, usize)>) -> Option<(usize, usize)> {
    selection.and_then(|(start, end)| {
        let start = start.min(text.len());
        let end = end.min(text.len());
        if start < end {
            Some((start, end))
        } else {
            None
        }
    })
}

fn text_delete_selection(
    text: &mut String,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
) -> bool {
    let Some((start, end)) = text_selected_range(text, *selection) else {
        *selection = None;
        return false;
    };
    text.replace_range(start..end, "");
    *cursor = start;
    *selection = None;
    true
}

fn text_insert(
    text: &mut String,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
    insert: &str,
) {
    text_delete_selection(text, cursor, selection);
    let at = (*cursor).min(text.len());
    text.insert_str(at, insert);
    *cursor = at + insert.len();
    *selection = None;
}

fn text_backspace(text: &mut String, cursor: &mut usize, selection: &mut Option<(usize, usize)>) {
    if text_delete_selection(text, cursor, selection) {
        return;
    }
    if *cursor > 0 {
        let prev = prev_boundary(text, *cursor);
        text.replace_range(prev..*cursor, "");
        *cursor = prev;
    }
}

fn text_delete_forward(
    text: &mut String,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
) {
    if text_delete_selection(text, cursor, selection) {
        return;
    }
    if *cursor < text.len() {
        let next = next_boundary(text, *cursor);
        text.replace_range(*cursor..next, "");
    }
}

fn text_delete_word_back(
    text: &mut String,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
) {
    if text_delete_selection(text, cursor, selection) {
        return;
    }
    let prev = prev_word_boundary(text, *cursor);
    text.replace_range(prev..*cursor, "");
    *cursor = prev;
}

fn text_delete_word_forward(
    text: &mut String,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
) {
    if text_delete_selection(text, cursor, selection) {
        return;
    }
    let next = next_word_boundary(text, *cursor);
    text.replace_range(*cursor..next, "");
}

fn text_move_left(
    text: &str,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
    shift: bool,
) {
    if shift {
        match text_selected_range(text, *selection) {
            Some((start, end)) if *cursor == end => {
                let next = prev_boundary(text, end);
                *selection = if next > start {
                    Some((start, next))
                } else {
                    None
                };
                *cursor = next;
            }
            Some((start, end)) => {
                let next = prev_boundary(text, start);
                *selection = Some((next, end));
                *cursor = next;
            }
            None => {
                let next = prev_boundary(text, *cursor);
                *selection = if next < *cursor {
                    Some((next, *cursor))
                } else {
                    None
                };
                *cursor = next;
            }
        }
    } else {
        *cursor = text_selected_range(text, *selection)
            .map(|(start, _)| start)
            .unwrap_or_else(|| prev_boundary(text, *cursor));
        *selection = None;
    }
}

fn text_move_right(
    text: &str,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
    shift: bool,
) {
    if shift {
        match text_selected_range(text, *selection) {
            Some((start, end)) if *cursor == start => {
                let next = next_boundary(text, start);
                *selection = if next < end { Some((next, end)) } else { None };
                *cursor = next;
            }
            Some((start, end)) => {
                let next = next_boundary(text, end);
                *selection = Some((start, next));
                *cursor = next;
            }
            None => {
                let next = next_boundary(text, *cursor);
                *selection = if *cursor < next {
                    Some((*cursor, next))
                } else {
                    None
                };
                *cursor = next;
            }
        }
    } else {
        *cursor = text_selected_range(text, *selection)
            .map(|(_, end)| end)
            .unwrap_or_else(|| next_boundary(text, *cursor));
        *selection = None;
    }
}

fn text_move_home(
    text: &str,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
    shift: bool,
) {
    if shift {
        let end = text_selected_range(text, *selection)
            .map(|(_, end)| end)
            .unwrap_or(*cursor);
        *selection = if end > 0 { Some((0, end)) } else { None };
    } else {
        *selection = None;
    }
    *cursor = 0;
}

fn text_move_end(
    text: &str,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
    shift: bool,
) {
    let len = text.len();
    if shift {
        let start = text_selected_range(text, *selection)
            .map(|(start, _)| start)
            .unwrap_or(*cursor);
        *selection = if start < len {
            Some((start, len))
        } else {
            None
        };
    } else {
        *selection = None;
    }
    *cursor = len;
}

fn is_path_word_separator(ch: char) -> bool {
    ch.is_whitespace() || ch == '/'
}

fn prev_path_word_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while i > 0 {
        let prev = prev_boundary(text, i);
        if !text[prev..i].chars().all(is_path_word_separator) {
            break;
        }
        i = prev;
    }
    while i > 0 {
        let prev = prev_boundary(text, i);
        if text[prev..i].chars().all(is_path_word_separator) {
            break;
        }
        i = prev;
    }
    i
}

fn next_path_word_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while i < text.len() {
        let next = next_boundary(text, i);
        if !text[i..next].chars().all(is_path_word_separator) {
            break;
        }
        i = next;
    }
    while i < text.len() {
        let next = next_boundary(text, i);
        if text[i..next].chars().all(is_path_word_separator) {
            break;
        }
        i = next;
    }
    i
}

fn text_move_word(
    text: &str,
    cursor: &mut usize,
    selection: &mut Option<(usize, usize)>,
    left: bool,
    shift: bool,
) {
    let boundary = |index: usize| {
        if left {
            prev_path_word_boundary(text, index)
        } else {
            next_path_word_boundary(text, index)
        }
    };
    if shift {
        match text_selected_range(text, *selection) {
            Some((start, end)) if (left && *cursor == end) || (!left && *cursor == start) => {
                let next = boundary(*cursor);
                *selection = if left {
                    if next > start {
                        Some((start, next))
                    } else {
                        None
                    }
                } else if next < end {
                    Some((next, end))
                } else {
                    None
                };
                *cursor = next;
            }
            Some((start, end)) => {
                let next = boundary(*cursor);
                *selection = if left {
                    Some((next, end))
                } else {
                    Some((start, next))
                };
                *cursor = next;
            }
            None => {
                let next = boundary(*cursor);
                *selection = if left {
                    if next < *cursor {
                        Some((next, *cursor))
                    } else {
                        None
                    }
                } else if *cursor < next {
                    Some((*cursor, next))
                } else {
                    None
                };
                *cursor = next;
            }
        }
    } else {
        *cursor = text_selected_range(text, *selection)
            .map(|(start, end)| if left { start } else { end })
            .unwrap_or_else(|| boundary(*cursor));
        *selection = None;
    }
}

impl RenameState {
    fn new(path: PathBuf, name: String, is_dir: bool, show_extensions: bool) -> Self {
        let (text, hidden_ext) = ops::rename_display_text(&name, is_dir, show_extensions);
        let (start, end) = if hidden_ext.is_some() {
            (0, text.len())
        } else {
            ops::rename_selection_range(&text, is_dir)
        };
        Self {
            path,
            text,
            cursor: end,
            selection: Some((start, end)),
            hidden_ext,
            view_start: Cell::new(0),
            view_end: Cell::new(0),
            text_bounds: Rc::new(Cell::new(Bounds::default())),
            drag_anchor: None,
            text_size: crate::ui::RENAME_TEXT_SIZE,
            multiline: false,
        }
    }

    fn apply_view_mode(&mut self, view_mode: ViewMode) {
        self.multiline = view_mode.is_icons();
        self.text_size = if self.multiline {
            crate::ui::RENAME_ICON_TEXT_SIZE
        } else {
            crate::ui::RENAME_TEXT_SIZE
        };
    }

    fn byte_at(&self, x: f32, y: f32) -> usize {
        let bounds = self.text_bounds.get();
        let width = f32::from(bounds.size.width);
        if width <= 0.0 {
            return self.cursor.min(self.text.len());
        }
        if self.multiline {
            let lines = crate::ui::rename_layout(&self.text, width, self.text_size);
            let cursor = self.cursor.min(self.text.len());
            let cursor_line = crate::ui::rename_line_for_cursor(&lines, cursor);
            let first_line = crate::ui::rename_first_visible_line(lines.len(), cursor_line);
            let visible_count = (lines.len() - first_line).min(crate::ui::RENAME_ICON_MAX_LINES);
            let rel_y = y - f32::from(bounds.top());
            let rel_line = (rel_y / crate::ui::RENAME_ICON_LINE_HEIGHT)
                .floor()
                .clamp(0.0, visible_count.saturating_sub(1) as f32)
                as usize;
            let line = &lines[first_line + rel_line];
            let line_text = &self.text[line.start..line.end];
            return line.start
                + crate::ui::rename_byte_at_x_sized(
                    line_text,
                    0,
                    line_text.len(),
                    x - f32::from(bounds.left()),
                    self.text_size,
                );
        }
        let mut start = self.view_start.get().min(self.text.len());
        let mut end = self.view_end.get().min(self.text.len());
        if end <= start {
            start = 0;
            end = self.text.len();
        }
        crate::ui::rename_byte_at_x_sized(
            &self.text,
            start,
            end,
            x - f32::from(bounds.left()),
            self.text_size,
        )
    }

    #[cfg(test)]
    fn mouse_down(&mut self, x: f32, shift: bool, click_count: usize) -> bool {
        self.mouse_down_at(x, 0.0, shift, click_count)
    }

    fn mouse_down_at(&mut self, x: f32, y: f32, shift: bool, click_count: usize) -> bool {
        let before = (self.cursor, self.selection, self.drag_anchor);
        let ix = self.byte_at(x, y);
        if click_count >= 3 {
            self.select_all();
            self.drag_anchor = None;
        } else if click_count == 2 {
            let (start, end) = rename_word_range(&self.text, ix);
            self.selection = if start < end {
                Some((start, end))
            } else {
                None
            };
            self.cursor = end;
            self.drag_anchor = Some(start);
        } else if shift {
            let anchor = match self.selection {
                Some((start, end)) if self.cursor == start => end,
                Some((start, _)) => start,
                None => self.cursor,
            };
            self.selection = if anchor < ix {
                Some((anchor, ix))
            } else if ix < anchor {
                Some((ix, anchor))
            } else {
                None
            };
            self.cursor = ix;
            self.drag_anchor = Some(anchor);
        } else {
            self.cursor = ix;
            self.selection = None;
            self.drag_anchor = Some(ix);
        }
        before != (self.cursor, self.selection, self.drag_anchor)
    }

    #[cfg(test)]
    fn mouse_drag(&mut self, x: f32) -> bool {
        self.mouse_drag_at(x, 0.0)
    }

    fn mouse_drag_at(&mut self, x: f32, y: f32) -> bool {
        let Some(anchor) = self.drag_anchor else {
            return false;
        };
        let ix = self.byte_at(x, y);
        let selection = if anchor < ix {
            Some((anchor, ix))
        } else if ix < anchor {
            Some((ix, anchor))
        } else {
            None
        };
        if self.cursor == ix && self.selection == selection {
            return false;
        }
        self.cursor = ix;
        self.selection = selection;
        true
    }

    fn mouse_up(&mut self) -> bool {
        self.drag_anchor.take().is_some()
    }

    fn final_name(&self) -> String {
        let original = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        ops::rename_final_name(&self.text, original, self.hidden_ext.as_deref())
    }

    fn selected_range(&self) -> Option<(usize, usize)> {
        self.selection.and_then(|(start, end)| {
            let start = start.min(self.text.len());
            let end = end.min(self.text.len());
            if start < end {
                Some((start, end))
            } else {
                None
            }
        })
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selected_range() else {
            self.selection = None;
            return false;
        };
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.selection = None;
        true
    }

    fn insert(&mut self, text: &str) {
        self.delete_selection();
        let cursor = self.cursor.min(self.text.len());
        self.text.insert_str(cursor, text);
        self.cursor = cursor + text.len();
        self.selection = None;
    }

    fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor > 0 {
            let prev = prev_boundary(&self.text, self.cursor);
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
        }
    }

    fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor < self.text.len() {
            let next = next_boundary(&self.text, self.cursor);
            self.text.replace_range(self.cursor..next, "");
        }
    }

    fn delete_word_back(&mut self) {
        if self.delete_selection() {
            return;
        }
        let prev = prev_word_boundary(&self.text, self.cursor);
        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
    }

    fn delete_word_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let next = next_word_boundary(&self.text, self.cursor);
        self.text.replace_range(self.cursor..next, "");
    }

    fn move_left(&mut self, shift: bool) {
        if shift {
            match self.selected_range() {
                Some((start, end)) if self.cursor == end => {
                    let next = prev_boundary(&self.text, end);
                    self.selection = if next > start {
                        Some((start, next))
                    } else {
                        None
                    };
                    self.cursor = next;
                }
                Some((start, end)) => {
                    let next = prev_boundary(&self.text, start);
                    self.selection = Some((next, end));
                    self.cursor = next;
                }
                None => {
                    let next = prev_boundary(&self.text, self.cursor);
                    self.selection = if next < self.cursor {
                        Some((next, self.cursor))
                    } else {
                        None
                    };
                    self.cursor = next;
                }
            }
        } else {
            self.cursor = self
                .selected_range()
                .map(|(start, _)| start)
                .unwrap_or_else(|| prev_boundary(&self.text, self.cursor));
            self.selection = None;
        }
    }

    fn move_right(&mut self, shift: bool) {
        if shift {
            match self.selected_range() {
                Some((start, end)) if self.cursor == start => {
                    let next = next_boundary(&self.text, start);
                    self.selection = if next < end { Some((next, end)) } else { None };
                    self.cursor = next;
                }
                Some((start, end)) => {
                    let next = next_boundary(&self.text, end);
                    self.selection = Some((start, next));
                    self.cursor = next;
                }
                None => {
                    let next = next_boundary(&self.text, self.cursor);
                    self.selection = if self.cursor < next {
                        Some((self.cursor, next))
                    } else {
                        None
                    };
                    self.cursor = next;
                }
            }
        } else {
            self.cursor = self
                .selected_range()
                .map(|(_, end)| end)
                .unwrap_or_else(|| next_boundary(&self.text, self.cursor));
            self.selection = None;
        }
    }

    fn move_home(&mut self, shift: bool) {
        if shift {
            let end = self
                .selected_range()
                .map(|(_, end)| end)
                .unwrap_or(self.cursor);
            self.selection = if end > 0 { Some((0, end)) } else { None };
        } else {
            self.selection = None;
        }
        self.cursor = 0;
    }

    fn move_end(&mut self, shift: bool) {
        let len = self.text.len();
        if shift {
            let start = self
                .selected_range()
                .map(|(start, _)| start)
                .unwrap_or(self.cursor);
            self.selection = if start < len {
                Some((start, len))
            } else {
                None
            };
        } else {
            self.selection = None;
        }
        self.cursor = len;
    }

    fn move_word_left(&mut self, shift: bool) {
        text_move_word(
            &self.text,
            &mut self.cursor,
            &mut self.selection,
            true,
            shift,
        );
    }

    fn move_word_right(&mut self, shift: bool) {
        text_move_word(
            &self.text,
            &mut self.cursor,
            &mut self.selection,
            false,
            shift,
        );
    }

    fn select_all(&mut self) {
        self.selection = if self.text.is_empty() {
            None
        } else {
            Some((0, self.text.len()))
        };
        self.cursor = self.text.len();
    }
}

pub struct PathEdit {
    pub text: String,
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub view_start: Cell<usize>,
    pub view_end: Cell<usize>,
    pub text_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub completion: Option<PathCompletion>,
    drag_anchor: Option<usize>,
}

impl PathEdit {
    fn new_with_selection(text: String, select_all: bool) -> Self {
        let len = text.len();
        Self {
            text,
            cursor: len,
            selection: if select_all && len > 0 {
                Some((0, len))
            } else {
                None
            },
            view_start: Cell::new(0),
            view_end: Cell::new(len),
            text_bounds: Rc::new(Cell::new(Bounds::default())),
            completion: None,
            drag_anchor: None,
        }
    }

    fn selected_range(&self) -> Option<(usize, usize)> {
        text_selected_range(&self.text, self.selection)
    }

    fn delete_selection(&mut self) -> bool {
        text_delete_selection(&mut self.text, &mut self.cursor, &mut self.selection)
    }

    fn insert(&mut self, insert: &str) {
        text_insert(
            &mut self.text,
            &mut self.cursor,
            &mut self.selection,
            insert,
        );
    }

    fn backspace(&mut self) {
        text_backspace(&mut self.text, &mut self.cursor, &mut self.selection);
    }

    fn delete_forward(&mut self) {
        text_delete_forward(&mut self.text, &mut self.cursor, &mut self.selection);
    }

    fn delete_word_back(&mut self) {
        text_delete_word_back(&mut self.text, &mut self.cursor, &mut self.selection);
    }

    fn delete_word_forward(&mut self) {
        text_delete_word_forward(&mut self.text, &mut self.cursor, &mut self.selection);
    }

    fn move_left(&mut self, shift: bool) {
        text_move_left(&self.text, &mut self.cursor, &mut self.selection, shift);
    }

    fn move_right(&mut self, shift: bool) {
        text_move_right(&self.text, &mut self.cursor, &mut self.selection, shift);
    }

    fn move_word_left(&mut self, shift: bool) {
        text_move_word(
            &self.text,
            &mut self.cursor,
            &mut self.selection,
            true,
            shift,
        );
    }

    fn move_word_right(&mut self, shift: bool) {
        text_move_word(
            &self.text,
            &mut self.cursor,
            &mut self.selection,
            false,
            shift,
        );
    }

    fn move_home(&mut self, shift: bool) {
        text_move_home(&self.text, &mut self.cursor, &mut self.selection, shift);
    }

    fn move_end(&mut self, shift: bool) {
        text_move_end(&self.text, &mut self.cursor, &mut self.selection, shift);
    }

    fn select_all(&mut self) {
        self.selection = if self.text.is_empty() {
            None
        } else {
            Some((0, self.text.len()))
        };
        self.cursor = self.text.len();
    }

    fn set_cursor(&mut self, index: usize) {
        let mut index = index.min(self.text.len());
        while !self.text.is_char_boundary(index) {
            index -= 1;
        }
        self.cursor = index;
        self.selection = None;
        self.completion = None;
    }

    fn byte_at_x(&self, x: f32) -> usize {
        let mut start = self.view_start.get().min(self.text.len());
        let mut end = self.view_end.get().min(self.text.len());
        if end <= start {
            start = 0;
            end = self.text.len();
        }
        crate::ui::rename_byte_at_x(&self.text, start, end, x)
    }

    fn mouse_down_at(&mut self, x: f32, shift: bool, click_count: usize) -> bool {
        let before = (self.cursor, self.selection, self.drag_anchor);
        let ix = self.byte_at_x(x);
        self.completion = None;
        if click_count >= 3 {
            self.select_all();
            self.drag_anchor = None;
        } else if click_count == 2 {
            let (start, end) = rename_word_range(&self.text, ix);
            self.selection = if start < end {
                Some((start, end))
            } else {
                None
            };
            self.cursor = end;
            self.drag_anchor = Some(start);
        } else if shift {
            let anchor = match self.selection {
                Some((start, end)) if self.cursor == start => end,
                Some((start, _)) => start,
                None => self.cursor,
            };
            self.selection = if anchor < ix {
                Some((anchor, ix))
            } else if ix < anchor {
                Some((ix, anchor))
            } else {
                None
            };
            self.cursor = ix;
            self.drag_anchor = Some(anchor);
        } else {
            self.cursor = ix;
            self.selection = None;
            self.drag_anchor = Some(ix);
        }
        before != (self.cursor, self.selection, self.drag_anchor)
    }

    fn mouse_drag_at(&mut self, x: f32) -> bool {
        let Some(anchor) = self.drag_anchor else {
            return false;
        };
        let ix = self.byte_at_x(x);
        let selection = if anchor < ix {
            Some((anchor, ix))
        } else if ix < anchor {
            Some((ix, anchor))
        } else {
            None
        };
        if self.cursor == ix && self.selection == selection {
            return false;
        }
        self.cursor = ix;
        self.selection = selection;
        true
    }

    fn mouse_up(&mut self) -> bool {
        self.drag_anchor.take().is_some()
    }
}

pub struct PropertiesState {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub location: String,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub mode: u32,
    pub edit_mode: u32,
    pub icon: &'static str,
    pub owner: String,
    pub owner_id: u32,
    pub group: String,
    pub group_id: u32,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub link_target: Option<String>,
    pub link_status: Option<String>,
    pub items: Option<u64>,
    pub files: Option<u64>,
    pub folders: Option<u64>,
    pub loading: bool,
    pub multiple: bool,
    pub error: Option<String>,
    pub free_space: Option<u64>,
    pub total_space: Option<u64>,
    pub is_drive: bool,
    cancel: Arc<AtomicBool>,
}

impl Drop for PropertiesState {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct OpenWithState {
    pub path: PathBuf,
    pub apps: Vec<AppEntry>,
    #[allow(dead_code)]
    pub loading: bool,
    #[allow(dead_code)]
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ConflictItem {
    pub source: PathBuf,
    pub target: PathBuf,
    pub is_dir: bool,
}

pub struct ConflictDialog {
    pub sources: Vec<PathBuf>,
    pub dest_dir: PathBuf,
    pub cut: bool,
    pub conflicts: Vec<ConflictItem>,
    pub index: usize,
    pub decisions: Vec<Option<ops::ConflictPolicy>>,
    pub apply_all: bool,
}

pub enum ConfirmAction {
    EmptyTrash,
    DeletePermanent(Vec<PathBuf>),
}

pub struct ConfirmDialog {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub action: ConfirmAction,
}

#[derive(Default)]
pub struct PatternDialog {
    pub query: String,
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub case_sensitive: bool,
    pub add_to_selection: bool,
}

pub struct BulkRenameDialog {
    pub template: String,
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub items: Vec<bulk_rename::RenameItem>,
    pub preview: bulk_rename::RenamePreview,
    pub error: Option<String>,
}

pub struct PickerState {
    pub request: PickerRequest,
    pub filename: String,
    pub filename_cursor: usize,
    pub filename_selection: Option<(usize, usize)>,
    pub error: Option<String>,
    pub(crate) filename_bounds: Rc<Cell<Bounds<Pixels>>>,
    window_handle: Option<AnyWindowHandle>,
}

impl PickerState {
    fn new(request: PickerRequest) -> Self {
        let filename = match request.kind {
            PickerKind::SaveFile => request.current_name.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let len = filename.len();
        Self {
            request,
            filename,
            filename_cursor: len,
            filename_selection: None,
            error: None,
            filename_bounds: Rc::new(Cell::new(Bounds::default())),
            window_handle: None,
        }
    }

    pub fn title(&self) -> String {
        let custom = self.request.title.trim();
        if !custom.is_empty() {
            return custom.to_string();
        }
        match self.request.kind {
            PickerKind::OpenFile if self.request.directory => "Seleccionar carpeta",
            PickerKind::OpenFile => "Abrir archivo",
            PickerKind::SaveFile | PickerKind::SaveFiles => "Guardar archivo",
        }
        .to_string()
    }

    pub fn accept_label(&self) -> String {
        if let Some(label) = self.request.accept_label.as_deref() {
            let clean = label.replace('_', "");
            if !clean.trim().is_empty() {
                return clean.trim().to_string();
            }
        }
        match self.request.kind {
            PickerKind::OpenFile if self.request.directory => "Seleccionar carpeta",
            PickerKind::OpenFile => "Abrir",
            PickerKind::SaveFile | PickerKind::SaveFiles => "Guardar",
        }
        .to_string()
    }
}

impl BulkRenameDialog {
    fn new(items: Vec<bulk_rename::RenameItem>) -> Self {
        let template = bulk_rename::DEFAULT_TEMPLATE.to_string();
        let preview = bulk_rename::build_preview(&items, &template);
        let cursor = template.len();
        Self {
            template,
            cursor,
            selection: None,
            items,
            preview,
            error: None,
        }
    }

    fn refresh(&mut self) {
        self.preview = bulk_rename::build_preview(&self.items, &self.template);
        self.error = None;
    }
}

pub struct OperationProgress {
    id: u64,
    pub label: String,
    pub done: u64,
    pub total: u64,
    #[allow(dead_code)]
    pub current: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct StatusSummary {
    pub total: usize,
    pub folders: usize,
    pub files: usize,
    pub total_bytes: u64,
    pub free_bytes: Option<u64>,
    pub selected: usize,
    pub selected_count: usize,
    pub selected_bytes: u64,
    pub selected_folders: usize,
    pub selected_files: usize,
    pub selected_name: Option<String>,
    pub selected_size: Option<u64>,
    pub selected_kind: Option<String>,
    pub selected_is_dir: bool,
    pub searching: bool,
    pub search_loading: bool,
    pub truncated: bool,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
struct StatusCounts {
    folders: usize,
    files: usize,
    total_bytes: u64,
    selected_count: usize,
    selected_bytes: u64,
    selected_folders: usize,
    selected_files: usize,
    selected_name: Option<String>,
    selected_size: Option<u64>,
    selected_kind: Option<String>,
    selected_is_dir: bool,
}

fn compute_status_counts(
    entries: &[Entry],
    visible: &[usize],
    selected: &HashSet<PathBuf>,
) -> StatusCounts {
    let mut counts = StatusCounts::default();
    for &ix in visible {
        let Some(entry) = entries.get(ix) else {
            continue;
        };
        if entry.is_dir() {
            counts.folders += 1;
        } else {
            counts.files += 1;
            counts.total_bytes = counts.total_bytes.saturating_add(entry.size);
        }
        if selected.contains(&entry.path) {
            counts.selected_count += 1;
            if entry.is_dir() {
                counts.selected_folders += 1;
            } else {
                counts.selected_files += 1;
                counts.selected_bytes = counts.selected_bytes.saturating_add(entry.size);
            }
            if counts.selected_count == 1 {
                counts.selected_name = Some(entry.name.clone());
                counts.selected_kind = Some(file_kind::describe_entry_status(entry));
                counts.selected_is_dir = entry.is_dir();
                counts.selected_size = if entry.is_dir() {
                    None
                } else {
                    Some(entry.size)
                };
            } else {
                counts.selected_name = None;
                counts.selected_kind = None;
                counts.selected_is_dir = false;
                counts.selected_size = None;
            }
        }
    }
    counts
}

#[derive(Clone, Copy, Debug)]
pub struct MenuAnchor {
    pub left: Pixels,
    pub right: Pixels,
    pub bottom: Pixels,
    pub align_right: bool,
}

impl MenuAnchor {
    pub fn from_bounds(bounds: Bounds<Pixels>, align_right: bool) -> Self {
        Self {
            left: bounds.origin.x,
            right: bounds.origin.x + bounds.size.width,
            bottom: bounds.origin.y + bounds.size.height,
            align_right,
        }
    }

    pub fn from_point(pos: Point<Pixels>) -> Self {
        Self {
            left: pos.x,
            right: pos.x,
            bottom: pos.y,
            align_right: false,
        }
    }
}

#[derive(Clone)]
pub enum MenuAction {
    Open(PathBuf),
    OpenHistory(usize),
    OpenWith(PathBuf),
    OpenInNewTab(PathBuf),
    OpenTerminal(PathBuf),
    Cut,
    Copy,
    Paste,
    Rename,
    BulkRename,
    Share,
    Delete,
    DeletePermanent,
    RestoreFromTrash,
    NewFolder,
    NewFile,
    NewCsv,
    Compress,
    CompressTarGz,
    Extract(PathBuf),
    ExtractHere(PathBuf),
    Execute(PathBuf),
    Properties(PathBuf),
    PropertiesSelection,
    SelectAll,
    SelectNone,
    InvertSelection,
    SelectByPattern,
    RunUca {
        action: Box<UcaAction>,
        files: Vec<PathBuf>,
        working_dir: PathBuf,
    },
    Refresh,
    ToggleHidden,
    ToggleExtensions,
    EmptyTrash,
    SetSort(SortKey, bool),
    SetView(ViewMode),
    SetSearchScope(SearchScope),
    ClearSearch,
    Undo,
    Unmount(PathBuf),
    Eject(PathBuf),
    Mount(String),
    CopyPath(PathBuf),
    CopyPathSelection,
    NewTab,
    CloseTab,
    OpenInNewWindow(PathBuf),
    Compress7z,
    CompressTar,
    NewMarkdown,
    NewJson,
    NewZip,
    NewShortcut,
    NewFromTemplate(PathBuf),
    PinToHome(PathBuf),
    UnpinFromHome(PathBuf),
    AddFavorite(PathBuf),
    RemoveFavorite(PathBuf),
    ToggleDetailsPane,
    TogglePreviewPane,
    ToggleFoldersFirst,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Redo,
    DuplicateTab,
    CloseOtherTabs,
    CloseTabsRight,
    ReopenClosedTab,
    OpenSettings,
    #[allow(dead_code)]
    Noop,
}

#[derive(Clone)]
pub struct MenuItem {
    pub label: String,
    pub icon: Option<&'static str>,
    pub shortcut: Option<&'static str>,
    pub action: MenuAction,
    pub enabled: bool,
    pub checked: bool,
    pub separator_before: bool,
    pub submenu: Option<Vec<MenuItem>>,
}

pub struct Menu {
    pub pos: Point<Pixels>,
    pub items: Vec<MenuItem>,
    pub anchor: Option<MenuAnchor>,
    pub side: bool,
    pub highlight: Option<usize>,
    pub parent_ix: Option<usize>,
}

fn trash_has_items() -> bool {
    std::fs::read_dir(places::trash_dir())
        .ok()
        .and_then(|mut reader| reader.next())
        .is_some()
}

pub(crate) fn is_quick_action(action: &MenuAction) -> bool {
    matches!(
        action,
        MenuAction::Cut
            | MenuAction::Copy
            | MenuAction::Rename
            | MenuAction::Share
            | MenuAction::RestoreFromTrash
            | MenuAction::Delete
    )
}

fn submenu_push(menus: &mut Vec<Menu>, ix: usize, anchor: MenuAnchor) -> bool {
    let Some(root) = menus.first() else {
        return false;
    };
    let Some(item) = root.items.get(ix) else {
        return false;
    };
    if !item.enabled {
        return false;
    }
    let Some(items) = item.submenu.clone() else {
        return false;
    };
    if menus.len() > 1 && menus.last().and_then(|menu| menu.parent_ix) == Some(ix) {
        return false;
    }
    menus.truncate(1);
    menus.push(Menu {
        pos: anchor_fallback(anchor),
        items,
        anchor: Some(anchor),
        side: true,
        highlight: None,
        parent_ix: Some(ix),
    });
    true
}

#[cfg(test)]
fn submenu_close(menus: &mut Vec<Menu>) -> bool {
    if menus.len() > 1 {
        menus.pop();
        true
    } else {
        false
    }
}

fn hover_menu(menus: &mut Vec<Menu>, ix: usize, anchor: Option<MenuAnchor>) -> bool {
    let (has_submenu, enabled) = {
        let Some(root) = menus.first_mut() else {
            return false;
        };
        if ix >= root.items.len() {
            return false;
        }
        let enabled = root.items[ix].enabled;
        root.highlight = if enabled { Some(ix) } else { None };
        (root.items[ix].submenu.is_some(), enabled)
    };
    if enabled && has_submenu {
        if let Some(anchor) = anchor {
            submenu_push(menus, ix, anchor);
        }
    } else if menus.len() > 1 {
        menus.pop();
    }
    true
}

fn unhover_menu(menus: &mut [Menu], ix: usize) -> bool {
    if menus.len() > 1 {
        return false;
    }
    if menus.first().and_then(|menu| menu.highlight) != Some(ix) {
        return false;
    }
    if let Some(root) = menus.first_mut() {
        root.highlight = None;
    }
    true
}

fn clear_menu_pointer_state(menus: &mut Vec<Menu>) -> bool {
    if menus.is_empty() {
        return false;
    }
    let mut changed = menus.len() > 1;
    menus.truncate(1);
    if let Some(root) = menus.first_mut()
        && root.highlight.take().is_some()
    {
        changed = true;
    }
    changed
}

fn move_menu_highlight(menus: &mut [Menu], step: isize) -> bool {
    let Some(menu) = menus.last_mut() else {
        return false;
    };
    let len = menu.items.len();
    if len == 0 {
        return false;
    }
    let mut ix = match menu.highlight {
        Some(current) => current as isize,
        None if step > 0 => -1,
        None => len as isize,
    };
    for _ in 0..len {
        ix = (ix + step).rem_euclid(len as isize);
        let item = &menu.items[ix as usize];
        if item.enabled && !item.label.is_empty() && item.label != "-" {
            menu.highlight = Some(ix as usize);
            return true;
        }
    }
    false
}

fn menu_keyboard_anchor(menus: &[Menu], ix: usize) -> MenuAnchor {
    let (x, y) = menus
        .last()
        .map(|top| (f32::from(top.pos.x), f32::from(top.pos.y)))
        .unwrap_or((0.0, 0.0));
    MenuAnchor {
        left: px(x + 300.),
        right: px(x + 300.),
        bottom: px(y + 40. + ix as f32 * 32.),
        align_right: false,
    }
}

impl Menu {
    /// Resolves the menu's top-left corner from its anchor (or fallback position),
    /// clamping it inside the viewport and flipping above the anchor when needed.
    #[allow(dead_code)]
    pub fn resolved_position(
        &self,
        viewport: Size<Pixels>,
        menu_size: Size<Pixels>,
    ) -> Point<Pixels> {
        let margin = 4.0f32;
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let menu_width = f32::from(menu_size.width);
        let menu_height = f32::from(menu_size.height);
        let (mut x, mut y) = match self.anchor {
            Some(anchor) => {
                let left = f32::from(anchor.left);
                let right = f32::from(anchor.right);
                let bottom = f32::from(anchor.bottom);
                if self.side {
                    let mut x = right;
                    if x + menu_width > viewport_width - margin
                        && left - menu_width - margin >= margin
                    {
                        x = left - menu_width - margin;
                    }
                    (x, bottom + margin)
                } else {
                    let x = if anchor.align_right {
                        right - menu_width
                    } else {
                        left
                    };
                    let mut y = bottom + margin;
                    if y + menu_height > viewport_height - margin
                        && bottom - menu_height - margin >= margin
                    {
                        y = bottom - menu_height - margin;
                    }
                    (x, y)
                }
            }
            None => (f32::from(self.pos.x), f32::from(self.pos.y)),
        };
        let max_x = (viewport_width - menu_width - margin).max(margin);
        let max_y = (viewport_height - menu_height - margin).max(margin);
        x = x.clamp(margin, max_x);
        y = y.clamp(margin, max_y);
        point(px(x), px(y))
    }
}

#[derive(Clone, Debug)]
enum UndoAction {
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    Move {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Trash {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Created {
        path: PathBuf,
        is_dir: bool,
        content: Vec<u8>,
    },
    BulkRename {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
}

struct UndoOutcome {
    restored: Vec<PathBuf>,
    errors: Vec<String>,
    target_dir: Option<PathBuf>,
    redo_action: Option<UndoAction>,
    retry_undo: Option<UndoAction>,
}

fn execute_undo(action: UndoAction) -> UndoOutcome {
    match action {
        UndoAction::Rename { from, to } => match ops::undo_rename(&from, &to) {
            Ok(()) => UndoOutcome {
                target_dir: from.parent().map(Path::to_path_buf),
                restored: vec![from.clone()],
                errors: Vec::new(),
                redo_action: Some(UndoAction::Rename { from, to }),
                retry_undo: None,
            },
            Err(error) => UndoOutcome {
                restored: Vec::new(),
                errors: vec![error],
                target_dir: None,
                redo_action: None,
                retry_undo: None,
            },
        },
        UndoAction::BulkRename { pairs } => {
            let mut restored = Vec::new();
            let mut failed = Vec::new();
            let mut errors = Vec::new();
            for (old, new) in pairs.iter().rev() {
                match ops::undo_rename(old, new) {
                    Ok(()) => restored.push(old.clone()),
                    Err(error) => {
                        errors.push(error);
                        failed.push((old.clone(), new.clone()));
                    }
                }
            }
            let failed_set: HashSet<_> = failed.iter().cloned().collect();
            let done: Vec<(PathBuf, PathBuf)> = pairs
                .iter()
                .filter(|pair| !failed_set.contains(*pair))
                .cloned()
                .collect();
            let target_dir = restored
                .first()
                .and_then(|path| path.parent())
                .map(Path::to_path_buf);
            UndoOutcome {
                restored,
                errors,
                target_dir,
                redo_action: (!done.is_empty()).then_some(UndoAction::BulkRename { pairs: done }),
                retry_undo: (!failed.is_empty())
                    .then_some(UndoAction::BulkRename { pairs: failed }),
            }
        }
        UndoAction::Move { pairs } => {
            let (restored, failed, errors) = ops::undo_move(&pairs);
            let failed_set: HashSet<_> = failed.iter().cloned().collect();
            let done: Vec<(PathBuf, PathBuf)> = pairs
                .iter()
                .filter(|pair| !failed_set.contains(*pair))
                .cloned()
                .collect();
            let target_dir = restored
                .first()
                .and_then(|p| p.parent())
                .map(Path::to_path_buf);
            UndoOutcome {
                restored,
                errors,
                target_dir,
                redo_action: (!done.is_empty()).then_some(UndoAction::Move { pairs: done }),
                retry_undo: (!failed.is_empty()).then_some(UndoAction::Move { pairs: failed }),
            }
        }
        UndoAction::Trash { pairs } => {
            let (restored, failed, errors) = ops::restore_trash_pairs(&pairs);
            let failed_set: HashSet<_> = failed.iter().cloned().collect();
            let done: Vec<(PathBuf, PathBuf)> = pairs
                .iter()
                .filter(|pair| !failed_set.contains(*pair))
                .cloned()
                .collect();
            let target_dir = restored
                .first()
                .and_then(|p| p.parent())
                .map(Path::to_path_buf);
            UndoOutcome {
                restored,
                errors,
                target_dir,
                redo_action: (!done.is_empty()).then_some(UndoAction::Trash { pairs: done }),
                retry_undo: (!failed.is_empty()).then_some(UndoAction::Trash { pairs: failed }),
            }
        }
        UndoAction::Created {
            path,
            is_dir,
            content,
        } => match ops::undo_created(&path, is_dir, &content) {
            Ok(()) => UndoOutcome {
                restored: Vec::new(),
                errors: Vec::new(),
                target_dir: path.parent().map(Path::to_path_buf),
                redo_action: Some(UndoAction::Created {
                    path,
                    is_dir,
                    content,
                }),
                retry_undo: None,
            },
            Err(error) => UndoOutcome {
                restored: Vec::new(),
                errors: vec![error],
                target_dir: None,
                redo_action: None,
                retry_undo: None,
            },
        },
    }
}

fn execute_redo(action: UndoAction) -> (UndoOutcome, Option<UndoAction>) {
    match action {
        UndoAction::Rename { from, to } => match ops::redo_rename(&from, &to) {
            Ok(()) => (
                UndoOutcome {
                    target_dir: to.parent().map(Path::to_path_buf),
                    restored: vec![to.clone()],
                    errors: Vec::new(),
                    redo_action: None,
                    retry_undo: None,
                },
                Some(UndoAction::Rename { from, to }),
            ),
            Err(error) => (
                UndoOutcome {
                    restored: Vec::new(),
                    errors: vec![error],
                    target_dir: None,
                    redo_action: None,
                    retry_undo: None,
                },
                None,
            ),
        },
        UndoAction::BulkRename { pairs } => {
            let mut renamed = Vec::new();
            let mut failed = Vec::new();
            let mut errors = Vec::new();
            for (old, new) in &pairs {
                match ops::redo_rename(old, new) {
                    Ok(()) => renamed.push(new.clone()),
                    Err(error) => {
                        errors.push(error);
                        failed.push((old.clone(), new.clone()));
                    }
                }
            }
            let failed_set: HashSet<_> = failed.iter().cloned().collect();
            let done: Vec<(PathBuf, PathBuf)> = pairs
                .iter()
                .filter(|pair| !failed_set.contains(*pair))
                .cloned()
                .collect();
            let target_dir = renamed
                .first()
                .and_then(|path| path.parent())
                .map(Path::to_path_buf);
            let updated = (!done.is_empty()).then_some(UndoAction::BulkRename { pairs: done });
            (
                UndoOutcome {
                    restored: renamed,
                    errors,
                    target_dir,
                    redo_action: None,
                    retry_undo: None,
                },
                updated,
            )
        }
        UndoAction::Move { pairs } => {
            let (moved, failed, errors) = ops::redo_move(&pairs);
            let failed_set: HashSet<_> = failed.iter().cloned().collect();
            let done: Vec<(PathBuf, PathBuf)> = pairs
                .iter()
                .filter(|pair| !failed_set.contains(*pair))
                .cloned()
                .collect();
            let target_dir = moved
                .first()
                .and_then(|p| p.parent())
                .map(Path::to_path_buf);
            let updated = (!done.is_empty()).then_some(UndoAction::Move { pairs: done });
            (
                UndoOutcome {
                    restored: moved,
                    errors,
                    target_dir,
                    redo_action: None,
                    retry_undo: None,
                },
                updated,
            )
        }
        UndoAction::Trash { pairs } => {
            let originals: Vec<PathBuf> =
                pairs.iter().map(|(original, _)| original.clone()).collect();
            let (new_pairs, errors) = ops::trash(&originals);
            let restored: Vec<PathBuf> = new_pairs
                .iter()
                .map(|(_, trashed)| trashed.clone())
                .collect();
            let updated = (!new_pairs.is_empty()).then_some(UndoAction::Trash { pairs: new_pairs });
            (
                UndoOutcome {
                    restored,
                    errors,
                    target_dir: None,
                    redo_action: None,
                    retry_undo: None,
                },
                updated,
            )
        }
        UndoAction::Created {
            path,
            is_dir,
            content,
        } => match ops::redo_created(&path, is_dir, &content) {
            Ok(()) => (
                UndoOutcome {
                    target_dir: path.parent().map(Path::to_path_buf),
                    restored: vec![path.clone()],
                    errors: Vec::new(),
                    redo_action: None,
                    retry_undo: None,
                },
                Some(UndoAction::Created {
                    path,
                    is_dir,
                    content,
                }),
            ),
            Err(error) => (
                UndoOutcome {
                    restored: Vec::new(),
                    errors: vec![error],
                    target_dir: None,
                    redo_action: None,
                    retry_undo: None,
                },
                None,
            ),
        },
    }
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
    pub search_cursor: usize,
    pub search_selection: Option<(usize, usize)>,
    pub tab_panel: Option<TabPanelState>,
    pub(crate) tab_panel_max_scroll: Cell<f32>,
    pub menus: Vec<Menu>,
    pub settings: Settings,
    pub settings_open: bool,
    pub default_explorer_error: Option<String>,
    pub thumbs: HashMap<PathBuf, ThumbState>,
    pub preview_image: Option<(PathBuf, Arc<RenderImage>)>,
    free_space_cache: RefCell<HashMap<PathBuf, (Instant, Option<u64>)>>,
    pub properties: Option<PropertiesState>,
    pub status: Option<String>,
    pub focus_handle: FocusHandle,
    pub places: Vec<Place>,
    pub open_with: Option<OpenWithState>,
    pub progress: Option<OperationProgress>,
    pub details_pane: bool,
    pub preview_pane: bool,
    pub conflict: Option<ConflictDialog>,
    pub confirm: Option<ConfirmDialog>,
    pub pattern_dialog: Option<PatternDialog>,
    pub bulk_rename: Option<BulkRenameDialog>,
    pub picker: Option<PickerState>,
    pub pinned: Vec<PathBuf>,
    pub favorites: Vec<PathBuf>,
    pub address_anchor: Option<MenuAnchor>,
    pub address_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub(crate) tab_bounds: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    pub(crate) tab_drag_target: Option<usize>,
    pub(crate) marquee: Rc<RefCell<Option<MarqueeState>>>,
    watcher: Option<crate::watch::DirWatcher>,
    pub column_widths: ColumnWidths,
    column_drag: Option<ColumnDragStart>,
    pub(crate) h_scroll_max: Cell<f32>,
    pending_click: Option<PendingClick>,
    undo_stack: Vec<UndoAction>,
    redo_stack: Vec<UndoAction>,
    closed_tabs: Vec<PathBuf>,
    pub(crate) type_ahead: String,
    type_ahead_at: Option<std::time::Instant>,
    type_ahead_serial: u64,
    path_edit_fresh: bool,
    pending_dir_refresh: bool,
    next_request: u64,
    next_operation: u64,
    thumb_queue: VecDeque<PathBuf>,
    thumb_order: VecDeque<PathBuf>,
    thumb_worker_running: bool,
    thumb_last_notify: Option<Instant>,
    thumb_dirty: bool,
    thumbs_dir: Option<PathBuf>,
    preview_request: u64,
    preview_pending: Option<PathBuf>,
    preview_cancel: Option<Arc<AtomicBool>>,
    preview_failed: Option<PathBuf>,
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

fn window_options(bounds: Bounds<Pixels>, composited: bool) -> WindowOptions {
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
    }
}

fn install_fonts(cx: &mut App) {
    static FONTS: Once = Once::new();
    FONTS.call_once(|| {
        let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
            std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/selawk.ttf")),
            std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/selawksb.ttf")),
            std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/selawkb.ttf")),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            eprintln!("no se pudieron cargar las fuentes: {error}");
        }
    });
}

type MainWindowSlot = Rc<RefCell<Option<(WeakEntity<FileManagerApp>, AnyWindowHandle)>>>;

fn open_main_window(
    cx: &mut App,
    initial: Option<PathBuf>,
    extra_paths: Vec<PathBuf>,
    extra_requests: Vec<crate::dbus::Request>,
    main_window: MainWindowSlot,
) {
    install_fonts(cx);
    let composited = compositor_running();
    let bounds = Bounds::centered(None, size(px(1200.), px(720.)), cx);
    let (dir, select) = match initial {
        Some(path) if path.is_dir() => (path, None),
        Some(path) => {
            let parent = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(places::home_dir);
            (parent, Some(path))
        }
        None => (places::home_dir(), None),
    };
    cx.open_window(window_options(bounds, composited), move |window, cx| {
        window.on_next_frame(|window, _| window.zoom_window());
        let app = cx.new(|cx| FileManagerApp::new_at(dir.clone(), select.clone(), cx));
        let handle = app.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        let window_handle = window.window_handle();
        if let Ok(mut guard) = main_window.try_borrow_mut() {
            *guard = Some((app.downgrade(), window_handle));
        }
        if !extra_paths.is_empty() || !extra_requests.is_empty() {
            app.update(cx, |app, cx| {
                for path in extra_paths {
                    app.open_in_new_tab(path, cx);
                }
                for request in extra_requests {
                    app.handle_dbus_request(request, cx);
                }
            });
        }
        app
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}

pub(crate) fn open_picker_window(
    cx: &mut App,
    request: PickerRequest,
    portal_cancels: Arc<Mutex<Vec<String>>>,
) {
    install_fonts(cx);
    let composited = compositor_running();
    let bounds = Bounds::centered(None, size(px(920.), px(640.)), cx);
    let title = PickerState::new(request.clone()).title();
    let id = request.id.clone();
    cx.open_window(window_options(bounds, composited), move |window, cx| {
        window.set_window_title(&title);
        let app = cx.new(|cx| FileManagerApp::new_picker(request.clone(), cx));
        let window_handle = window.window_handle();
        app.update(cx, |app, _| {
            if let Some(picker) = app.picker.as_mut() {
                picker.window_handle = Some(window_handle);
            }
        });
        let close_weak = app.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = close_weak.update(cx, |app, cx| app.cancel_picker_on_close(cx));
            true
        });
        let handle = app.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        window.activate_window();
        let weak = app.downgrade();
        cx.spawn(async move |cx: &mut AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                if weak.upgrade().is_none() {
                    break;
                }
                let cancelled = portal_cancels
                    .lock()
                    .ok()
                    .and_then(|mut guard| {
                        guard
                            .iter()
                            .position(|candidate| candidate == &id)
                            .map(|position| {
                                guard.remove(position);
                            })
                    })
                    .is_some();
                if cancelled {
                    let _ = window_handle.update(cx, |_, window, _| window.remove_window());
                    break;
                }
            }
        })
        .detach();
        app
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}

fn spawn_runtime_poller(
    cx: &mut App,
    pending: Option<Arc<Mutex<Vec<PathBuf>>>>,
    dbus_requests: Arc<Mutex<Vec<crate::dbus::Request>>>,
    portal_requests: Arc<Mutex<Vec<PickerRequest>>>,
    portal_cancels: Arc<Mutex<Vec<String>>>,
    main_window: MainWindowSlot,
    idle_quit: bool,
) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut idle_ticks = 0u32;
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let paths = pending
                .as_ref()
                .map(|pending| {
                    let mut guard = pending.lock().unwrap_or_else(|error| error.into_inner());
                    std::mem::take(&mut *guard)
                })
                .unwrap_or_default();
            let requests = dbus_requests
                .lock()
                .map(|mut guard| std::mem::take(&mut *guard))
                .unwrap_or_default();
            let picker_requests = portal_requests
                .lock()
                .map(|mut guard| std::mem::take(&mut *guard))
                .unwrap_or_default();
            if paths.is_empty() && requests.is_empty() && picker_requests.is_empty() {
                if idle_quit {
                    let no_windows = cx.update(|cx| cx.windows().is_empty());
                    if no_windows {
                        idle_ticks += 1;
                        if idle_ticks >= 12 {
                            cx.update(|cx| cx.quit());
                            break;
                        }
                    } else {
                        idle_ticks = 0;
                    }
                }
                continue;
            }
            idle_ticks = 0;
            let cancels = portal_cancels.clone();
            let main_window = main_window.clone();
            cx.update(move |cx| {
                for request in picker_requests {
                    open_picker_window(cx, request, cancels.clone());
                }
                if paths.is_empty() && requests.is_empty() {
                    return;
                }
                let current = main_window
                    .borrow()
                    .as_ref()
                    .map(|(weak, handle)| (weak.clone(), *handle));
                if let Some((weak, handle)) = current {
                    let paths_for_app = paths.clone();
                    let requests_for_app = requests.clone();
                    let updated = weak
                        .update(cx, |app, cx| {
                            for path in paths_for_app {
                                app.open_in_new_tab(path, cx);
                            }
                            for request in requests_for_app {
                                app.handle_dbus_request(request, cx);
                            }
                        })
                        .is_ok();
                    if updated {
                        let _ = handle.update(cx, |_, window, _| window.activate_window());
                        return;
                    }
                }
                if let Ok(mut guard) = main_window.try_borrow_mut() {
                    *guard = None;
                }
                let mut paths_iter = paths.into_iter();
                let initial = paths_iter.next();
                open_main_window(cx, initial, paths_iter.collect(), requests, main_window);
            });
        }
    })
    .detach();
}

fn reload_portal_when_ready() {
    let _ = std::thread::Builder::new()
        .name("portal-reload".into())
        .stack_size(64 * 1024)
        .spawn(|| {
            crate::dbus::wait_ready(Duration::from_secs(2));
            defaults::reload_desktop_portal();
        });
}

fn ensure_default_explorer_startup() {
    let mut settings = load_settings();
    if !settings.default_explorer {
        return;
    }
    let runner = defaults::SystemRunner;
    let env = defaults::XdgEnv::from_env();
    let previous = settings.previous_explorer.clone();
    let outcome = defaults::current_exe_path().and_then(|exe| {
        let portal_changed = !defaults::portal_registration_current(&env, &exe);
        defaults::enable(&runner, &env, &exe, &previous).map(|updated| (updated, portal_changed))
    });
    match outcome {
        Ok((updated, portal_changed)) => {
            if updated != settings.previous_explorer {
                settings.previous_explorer = updated;
                save_settings(&settings);
            }
            if portal_changed {
                reload_portal_when_ready();
            }
        }
        Err(error) => {
            eprintln!("no se pudo establecer como explorador predeterminado: {error}");
        }
    }
}

fn init_runtime(
    cx: &mut App,
    initial: Option<PathBuf>,
    pending: Option<Arc<Mutex<Vec<PathBuf>>>>,
    open_initial_window: bool,
) {
    let dbus_requests: Arc<Mutex<Vec<crate::dbus::Request>>> = Arc::new(Mutex::new(Vec::new()));
    let portal_requests: Arc<Mutex<Vec<PickerRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let portal_cancels: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let dbus_enabled = !open_initial_window || load_settings().default_explorer;
    crate::dbus::start(
        dbus_requests.clone(),
        portal_requests.clone(),
        portal_cancels.clone(),
        dbus_enabled,
    );
    if open_initial_window && dbus_enabled {
        ensure_default_explorer_startup();
    }
    let main_window: MainWindowSlot = Rc::new(RefCell::new(None));
    spawn_runtime_poller(
        cx,
        pending,
        dbus_requests,
        portal_requests,
        portal_cancels,
        main_window.clone(),
        !open_initial_window,
    );
    if open_initial_window {
        open_main_window(cx, initial, Vec::new(), Vec::new(), main_window);
    }
}

pub fn init_with_path_and_pending(
    cx: &mut App,
    path: Option<PathBuf>,
    pending: Option<Arc<Mutex<Vec<PathBuf>>>>,
) {
    init_runtime(cx, path, pending, true);
}

pub fn init_portal_service(cx: &mut App, pending: Option<Arc<Mutex<Vec<PathBuf>>>>) {
    init_runtime(cx, None, pending, false);
}

fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| places::home_dir().join(".config"));
    base.join("file-manager")
}

fn state_file_path() -> PathBuf {
    config_dir().join("state.txt")
}

fn settings_file_path() -> PathBuf {
    config_dir().join("settings.txt")
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" | "si" | "sí" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_view_mode(value: &str) -> Option<ViewMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "details" | "detalles" => Some(ViewMode::Details),
        "list" | "lista" => Some(ViewMode::List),
        "large" | "largeicons" | "iconos_grandes" => Some(ViewMode::LargeIcons),
        "medium" | "mediumicons" | "iconos_medianos" => Some(ViewMode::MediumIcons),
        "small" | "smallicons" | "iconos_pequenos" | "iconos_pequeños" => {
            Some(ViewMode::SmallIcons)
        }
        _ => None,
    }
}

fn view_mode_key(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::LargeIcons => "large",
        ViewMode::MediumIcons => "medium",
        ViewMode::SmallIcons => "small",
        ViewMode::List => "list",
        ViewMode::Details => "details",
    }
}

fn parse_sort_key(value: &str) -> Option<SortKey> {
    match value.trim().to_ascii_lowercase().as_str() {
        "name" | "nombre" => Some(SortKey::Name),
        "modified"
        | "modificacion"
        | "modificación"
        | "fecha_modificacion"
        | "fecha_modificación" => Some(SortKey::Modified),
        "created" | "creacion" | "creación" | "fecha_creacion" | "fecha_creación" => {
            Some(SortKey::Created)
        }
        "accessed" | "acceso" | "fecha_acceso" => Some(SortKey::Accessed),
        "type" | "tipo" => Some(SortKey::Type),
        "size" | "tamano" | "tamaño" => Some(SortKey::Size),
        _ => None,
    }
}

fn sort_key_key(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "name",
        SortKey::Modified => "modified",
        SortKey::Created => "created",
        SortKey::Accessed => "accessed",
        SortKey::Type => "type",
        SortKey::Size => "size",
    }
}

fn clamp_sidebar_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
    } else {
        SIDEBAR_DEFAULT_WIDTH
    }
}

fn clamp_icon_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(ICON_SIZE_MIN, ICON_SIZE_MAX)
    } else {
        ICON_SIZE_DEFAULT
    }
}

fn icon_size_for_value(icon_size: f32, mode: ViewMode) -> f32 {
    match mode {
        ViewMode::LargeIcons => icon_size,
        ViewMode::MediumIcons => icon_size * 0.67,
        ViewMode::SmallIcons => icon_size * 0.5,
        ViewMode::List | ViewMode::Details => 24.0,
    }
}

fn row_height_for_value(icon_size: f32, mode: ViewMode) -> f32 {
    let base = mode.cell_size().1;
    let scale = icon_size / ICON_SIZE_DEFAULT;
    (base * scale).clamp(18.0, 44.0)
}

fn cell_size_for_value(icon_size: f32, mode: ViewMode) -> (f32, f32) {
    if mode.is_icons() {
        let icon = icon_size_for_value(icon_size, mode);
        (icon + 24.0, icon + 36.0 + ICON_CELL_GAP_Y)
    } else {
        (mode.cell_size().0, row_height_for_value(icon_size, mode))
    }
}

fn columns_for_value(icon_size: f32, mode: ViewMode, viewport_width: f32) -> usize {
    if !mode.is_icons() {
        return 1;
    }
    let (width, _) = cell_size_for_value(icon_size, mode);
    if width <= 0.0 {
        return 1;
    }
    ((viewport_width / width).floor() as usize).max(1)
}

fn entries_equal(a: &[Entry], b: &[Entry]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).all(|(left, right)| {
        left.name == right.name
            && left.kind == right.kind
            && left.size == right.size
            && left.modified == right.modified
            && left.is_symlink == right.is_symlink
            && left.is_executable == right.is_executable
            && left.is_broken_link == right.is_broken_link
            && left.link_target_is_dir == right.link_target_is_dir
            && left.special == right.special
            && left.script == right.script
            && left.is_elf == right.is_elf
    })
}

fn lru_insert(order: &mut VecDeque<PathBuf>, path: &Path, limit: usize) -> Option<PathBuf> {
    if let Some(pos) = order.iter().position(|item| item == path) {
        if let Some(item) = order.remove(pos) {
            order.push_back(item);
        }
        return None;
    }
    order.push_back(path.to_path_buf());
    if order.len() > limit {
        order.pop_front()
    } else {
        None
    }
}

fn thumb_cache_evictions(
    order: &mut VecDeque<PathBuf>,
    visible: &HashSet<PathBuf>,
    limit: usize,
) -> Vec<PathBuf> {
    let mut evicted = Vec::new();
    while order.len() > limit {
        let Some(position) = order.iter().position(|path| !visible.contains(path)) else {
            break;
        };
        if let Some(path) = order.remove(position) {
            evicted.push(path);
        }
    }
    evicted
}

fn parse_settings(content: &str) -> Settings {
    let mut settings = Settings::default();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "theme" => {
                if let Some(choice) = ThemeChoice::parse(value) {
                    settings.theme = choice;
                }
            }
            "show_hidden" => {
                if let Some(value) = parse_bool(value) {
                    settings.show_hidden = value;
                }
            }
            "show_extensions" => {
                if let Some(value) = parse_bool(value) {
                    settings.show_extensions = value;
                }
            }
            "folders_first" => {
                if let Some(value) = parse_bool(value) {
                    settings.folders_first = value;
                }
            }
            "sort_key" => {
                if let Some(key) = parse_sort_key(value) {
                    settings.sort_key = key;
                }
            }
            "sort_asc" => {
                if let Some(value) = parse_bool(value) {
                    settings.sort_asc = value;
                }
            }
            "default_view" => {
                if let Some(mode) = parse_view_mode(value) {
                    settings.default_view = mode;
                }
            }
            "previews" => {
                if let Some(value) = parse_bool(value) {
                    settings.previews = value;
                }
            }
            "sidebar_width" => {
                if let Ok(width) = value.trim().parse::<f32>() {
                    settings.sidebar_width = clamp_sidebar_width(width);
                }
            }
            "sidebar_collapsed" => {
                if let Some(value) = parse_bool(value) {
                    settings.sidebar_collapsed = value;
                }
            }
            "icon_size" => {
                if let Ok(size) = value.trim().parse::<f32>() {
                    settings.icon_size = clamp_icon_size(size);
                }
            }
            "default_explorer" => {
                if let Some(value) = parse_bool(value) {
                    settings.default_explorer = value;
                }
            }
            "previous_explorer" => {
                settings.previous_explorer = value.trim().to_string();
            }
            "details_pane" => {
                if let Some(value) = parse_bool(value) {
                    settings.details_pane = value;
                }
            }
            "preview_pane" => {
                if let Some(value) = parse_bool(value) {
                    settings.preview_pane = value;
                }
            }
            "search_scope" => {
                if let Some(scope) = SearchScope::parse(value) {
                    settings.search_scope = scope;
                }
            }
            _ => {}
        }
    }
    settings
}

fn serialize_settings(settings: &Settings) -> String {
    format!(
        "theme={}\nshow_hidden={}\nshow_extensions={}\nfolders_first={}\nsort_key={}\nsort_asc={}\ndefault_view={}\npreviews={}\nsidebar_width={}\nsidebar_collapsed={}\nicon_size={}\ndefault_explorer={}\nprevious_explorer={}\ndetails_pane={}\npreview_pane={}\nsearch_scope={}\n",
        settings.theme.as_str(),
        settings.show_hidden,
        settings.show_extensions,
        settings.folders_first,
        sort_key_key(settings.sort_key),
        settings.sort_asc,
        view_mode_key(settings.default_view),
        settings.previews,
        settings.sidebar_width,
        settings.sidebar_collapsed,
        settings.icon_size,
        settings.default_explorer,
        settings.previous_explorer,
        settings.details_pane,
        settings.preview_pane,
        settings.search_scope.as_str(),
    )
}

fn load_settings() -> Settings {
    std::fs::read_to_string(settings_file_path())
        .map(|content| parse_settings(&content))
        .unwrap_or_default()
}

fn save_settings(settings: &Settings) {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, serialize_settings(settings));
}

fn palette_for(choice: ThemeChoice) -> Palette {
    let mode = match choice {
        ThemeChoice::System => theme::detect_mode(),
        ThemeChoice::Light => ThemeMode::Light,
        ThemeChoice::Dark => ThemeMode::Dark,
    };
    Palette::for_mode(mode)
}

fn result_status(result: Result<(), String>) -> Option<String> {
    result.err().map(|error| format!("Error: {error}"))
}

fn errors_status(errors: &[String]) -> Option<String> {
    if errors.is_empty() {
        None
    } else {
        Some(format!("Error: {}", errors.join("; ")))
    }
}

fn load_saved_lists() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut pinned = Vec::new();
    let mut favorites = Vec::new();
    let Ok(content) = std::fs::read_to_string(state_file_path()) else {
        return (pinned, favorites);
    };
    for line in content.lines() {
        if let Some(path) = line.strip_prefix("pin=") {
            let path = PathBuf::from(path);
            if !pinned.contains(&path) {
                pinned.push(path);
            }
        } else if let Some(path) = line.strip_prefix("fav=") {
            let path = PathBuf::from(path);
            if !favorites.contains(&path) {
                favorites.push(path);
            }
        }
    }
    (pinned, favorites)
}

fn save_saved_lists(pinned: &[PathBuf], favorites: &[PathBuf]) {
    let path = state_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut content = String::new();
    for item in pinned {
        if let Some(text) = item.to_str()
            && !text.contains('\n')
        {
            content.push_str("pin=");
            content.push_str(text);
            content.push('\n');
        }
    }
    for item in favorites {
        if let Some(text) = item.to_str()
            && !text.contains('\n')
        {
            content.push_str("fav=");
            content.push_str(text);
            content.push('\n');
        }
    }
    let _ = std::fs::write(path, content);
}

fn menu_item(
    label: &str,
    icon: Option<&'static str>,
    shortcut: Option<&'static str>,
    action: MenuAction,
    enabled: bool,
    checked: bool,
    separator_before: bool,
) -> MenuItem {
    MenuItem {
        label: label.to_string(),
        icon,
        shortcut,
        action,
        enabled,
        checked,
        separator_before,
        submenu: None,
    }
}

fn menu_item_submenu(
    label: &str,
    icon: Option<&'static str>,
    submenu: Vec<MenuItem>,
    enabled: bool,
    separator_before: bool,
) -> MenuItem {
    MenuItem {
        label: label.to_string(),
        icon,
        shortcut: None,
        action: MenuAction::Noop,
        enabled,
        checked: false,
        separator_before,
        submenu: Some(submenu),
    }
}

fn uca_icon(icon: &str) -> &'static str {
    let lower = icon.to_ascii_lowercase();
    if lower.contains("terminal") {
        "code"
    } else if lower.contains("folder") {
        "folder"
    } else if lower.contains("archive") || lower.contains("zip") {
        "archive"
    } else if lower.contains("image") || lower.contains("photo") {
        "image"
    } else if lower.contains("edit") || lower.contains("rename") {
        "rename"
    } else if lower.contains("delete") || lower.contains("trash") {
        "delete"
    } else if lower.contains("search") {
        "search"
    } else if lower.contains("document") || lower.contains("text") {
        "document"
    } else if lower.contains("play") || lower.contains("media") {
        "play"
    } else {
        "app_generic"
    }
}

fn is_executable_file(path: &Path) -> bool {
    if path.is_dir() {
        return false;
    }
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(crate) fn tab_title(path: &Path) -> String {
    if path.starts_with(places::trash_dir()) {
        return "Papelera de reciclaje".into();
    }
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

pub(crate) fn tab_drop_target(
    bounds: &HashMap<usize, Bounds<Pixels>>,
    pos: Point<Pixels>,
) -> Option<usize> {
    let x = f32::from(pos.x);
    let y = f32::from(pos.y);
    let mut best: Option<(usize, f32)> = None;
    let mut on_titlebar = false;
    for (&ix, bounds) in bounds {
        let top = f32::from(bounds.origin.y);
        let bottom = top + f32::from(bounds.size.height);
        if y < top || y > bottom {
            continue;
        }
        on_titlebar = true;
        let left = f32::from(bounds.origin.x);
        let right = left + f32::from(bounds.size.width);
        if x >= left && x <= right {
            return Some(ix);
        }
        let center = (left + right) / 2.0;
        let distance = (x - center).abs();
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((ix, distance));
        }
    }
    if on_titlebar {
        best.map(|(ix, _)| ix)
    } else {
        None
    }
}

pub(crate) const TAB_STANDARD_W: f32 = 240.0;
pub(crate) const TAB_MIN_ACTIVE_W: f32 = 148.0;
pub(crate) const TAB_MIN_INACTIVE_W: f32 = 28.0;
pub(crate) const TAB_HARD_ACTIVE_W: f32 = 96.0;
pub(crate) const TAB_ICON_FLOOR_W: f32 = 4.0;
pub(crate) const TAB_GAP: f32 = 2.0;
pub(crate) const TAB_TITLE_MIN_W: f32 = 88.0;
pub(crate) const TAB_PANEL_W: f32 = 360.0;
pub(crate) const TAB_PANEL_ROW_H: f32 = 44.0;
pub(crate) const TAB_PANEL_LIST_MAX_H: f32 = 352.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabStripLayout {
    pub active_w: f32,
    pub inactive_w: f32,
    pub show_active_title: bool,
    pub show_inactive_title: bool,
}

pub(crate) fn tab_strip_layout(strip_w: f32, count: usize) -> TabStripLayout {
    if count == 0 {
        return TabStripLayout {
            active_w: 0.0,
            inactive_w: 0.0,
            show_active_title: false,
            show_inactive_title: false,
        };
    }
    let n = count as f32;
    let gaps = TAB_GAP * (count as f32 - 1.0);
    let avail = (strip_w - gaps).max(0.0);
    let inactive_count = (count - 1) as f32;
    let min_total = TAB_MIN_ACTIVE_W + inactive_count * TAB_MIN_INACTIVE_W;
    let cross_total = n * TAB_MIN_ACTIVE_W;
    let pref_total = n * TAB_STANDARD_W;
    let (active_w, inactive_w) = if avail >= pref_total {
        (TAB_STANDARD_W, TAB_STANDARD_W)
    } else if avail >= cross_total {
        let f = if pref_total > cross_total {
            ((avail - cross_total) / (pref_total - cross_total)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let w = TAB_MIN_ACTIVE_W + f * (TAB_STANDARD_W - TAB_MIN_ACTIVE_W);
        (w, w)
    } else if avail >= min_total {
        let f = if cross_total > min_total {
            ((avail - min_total) / (cross_total - min_total)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let w_inactive = TAB_MIN_INACTIVE_W + f * (TAB_MIN_ACTIVE_W - TAB_MIN_INACTIVE_W);
        (TAB_MIN_ACTIVE_W, w_inactive)
    } else {
        let active_target = TAB_MIN_ACTIVE_W.min(avail);
        let remaining = (avail - active_target).max(0.0);
        let inactive_w = if inactive_count > 0.0 {
            remaining / inactive_count
        } else {
            0.0
        };
        if inactive_w >= TAB_ICON_FLOOR_W || inactive_count == 0.0 {
            (active_target, inactive_w)
        } else {
            let needed = TAB_HARD_ACTIVE_W + inactive_count * TAB_ICON_FLOOR_W;
            if avail >= needed {
                let active_w = (avail - inactive_count * TAB_ICON_FLOOR_W)
                    .clamp(TAB_HARD_ACTIVE_W, TAB_MIN_ACTIVE_W);
                let inactive_w = ((avail - active_w) / inactive_count).max(0.0);
                (active_w, inactive_w)
            } else {
                let scale = if needed > 0.0 {
                    (avail / needed).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (TAB_HARD_ACTIVE_W * scale, TAB_ICON_FLOOR_W * scale)
            }
        }
    };
    TabStripLayout {
        active_w,
        inactive_w,
        show_active_title: active_w >= TAB_TITLE_MIN_W,
        show_inactive_title: inactive_w >= TAB_TITLE_MIN_W,
    }
}

pub(crate) fn filter_tabs(tabs: &[Tab], query: &str) -> Vec<usize> {
    let terms: Vec<String> = query.split_whitespace().map(fs::fold_text).collect();
    tabs.iter()
        .enumerate()
        .filter_map(|(ix, tab)| {
            if terms.is_empty() {
                return Some(ix);
            }
            let title = fs::fold_text(&tab_title(&tab.path));
            let path = fs::fold_text(&tab.path.display().to_string());
            if terms
                .iter()
                .all(|term| title.contains(term) || path.contains(term))
            {
                Some(ix)
            } else {
                None
            }
        })
        .collect()
}

pub(crate) fn tab_panel_list_height(count: usize, viewport_h: f32) -> f32 {
    let max_h = (viewport_h - 40.0 - 124.0).clamp(88.0, TAB_PANEL_LIST_MAX_H);
    (count as f32 * TAB_PANEL_ROW_H).min(max_h)
}

pub(crate) fn tab_panel_max_scroll(count: usize, viewport_h: f32) -> f32 {
    (count as f32 * TAB_PANEL_ROW_H - tab_panel_list_height(count, viewport_h)).max(0.0)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TabPanelState {
    pub query: String,
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub scroll: f32,
    pub highlight: Option<usize>,
}

fn transfer_conflicts(paths: &[PathBuf], dest: &Path) -> Vec<ConflictItem> {
    let dest = normalize_path(dest);
    let mut conflicts = Vec::new();
    for src in paths {
        let src_norm = normalize_path(src);
        if src_norm.parent() == Some(dest.as_path()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(src) else {
            continue;
        };
        let name = src_norm
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archivo");
        let target = dest.join(name);
        if std::fs::symlink_metadata(&target).is_ok() {
            conflicts.push(ConflictItem {
                source: src.clone(),
                target,
                is_dir: meta.is_dir(),
            });
        }
    }
    conflicts
}

fn anchor_fallback(anchor: MenuAnchor) -> Point<Pixels> {
    point(anchor.left, anchor.bottom + px(4.))
}

fn history_step_state(
    history: &mut Vec<HistoryEntry>,
    history_pos: &mut usize,
    forward: bool,
) -> Option<PathBuf> {
    if history.is_empty() {
        return None;
    }
    *history_pos = (*history_pos).min(history.len() - 1);
    if forward {
        let mut target = None;
        let mut i = *history_pos + 1;
        while i < history.len() {
            if history[i].path.is_dir() {
                target = Some(i);
                break;
            }
            i += 1;
        }
        match target {
            Some(t) => {
                history.drain(*history_pos + 1..t);
                *history_pos += 1;
            }
            None => {
                history.truncate(*history_pos + 1);
                return None;
            }
        }
    } else {
        let mut target = None;
        let mut i = *history_pos;
        while i > 0 {
            i -= 1;
            if history[i].path.is_dir() {
                target = Some(i);
                break;
            }
        }
        match target {
            Some(t) => {
                history.drain(t + 1..*history_pos);
                *history_pos = t;
            }
            None => {
                history.drain(0..*history_pos);
                *history_pos = 0;
                return None;
            }
        }
    }
    history.get(*history_pos).map(|entry| entry.path.clone())
}

impl FileManagerApp {
    pub fn new_at(path: PathBuf, select: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self::new_inner(path, select, None, cx)
    }

    pub fn new_picker(request: PickerRequest, cx: &mut Context<Self>) -> Self {
        let start = request
            .current_folder
            .clone()
            .filter(|path| path.is_dir())
            .unwrap_or_else(places::home_dir);
        let select = match request.kind {
            PickerKind::SaveFile => request
                .current_name
                .as_ref()
                .map(|name| start.join(name))
                .filter(|path| path.is_file()),
            _ => None,
        };
        let picker = PickerState::new(request);
        Self::new_inner(start, select, Some(picker), cx)
    }

    fn new_inner(
        path: PathBuf,
        select: Option<PathBuf>,
        picker: Option<PickerState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = load_settings();
        let palette = palette_for(settings.theme);
        let focus_handle = cx.focus_handle();
        let (pinned, favorites) = load_saved_lists();
        let mut tab = Tab::new(path);
        tab.show_hidden = settings.show_hidden;
        tab.show_extensions = settings.show_extensions;
        tab.folders_first = settings.folders_first;
        tab.sort_key = settings.sort_key;
        tab.sort_asc = settings.sort_asc;
        tab.view_mode = settings.default_view;
        tab.search_scope = settings.search_scope;
        let details_pane = settings.details_pane;
        let preview_pane = settings.preview_pane;
        if let Some(select) = select {
            let mut pending = HashSet::new();
            pending.insert(select);
            tab.pending_select = Some(pending);
        }
        let mut app = Self {
            tabs: vec![tab],
            active: 0,
            palette,
            composited: compositor_running(),
            clipboard: None,
            rename: None,
            path_edit: None,
            search_active: false,
            search_cursor: 0,
            search_selection: None,
            tab_panel: None,
            tab_panel_max_scroll: Cell::new(0.0),
            menus: Vec::new(),
            settings,
            settings_open: false,
            default_explorer_error: None,
            thumbs: HashMap::new(),
            preview_image: None,
            free_space_cache: RefCell::new(HashMap::new()),
            properties: None,
            status: None,
            focus_handle,
            places: Vec::new(),
            open_with: None,
            progress: None,
            details_pane,
            preview_pane,
            conflict: None,
            confirm: None,
            pattern_dialog: None,
            bulk_rename: None,
            picker,
            pinned,
            favorites,
            address_anchor: None,
            address_bounds: std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
            tab_bounds: Rc::new(RefCell::new(HashMap::new())),
            tab_drag_target: None,
            marquee: Rc::new(RefCell::new(None)),
            watcher: crate::watch::DirWatcher::new(),
            column_widths: ColumnWidths::default(),
            column_drag: None,
            h_scroll_max: Cell::new(0.0),
            pending_click: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            closed_tabs: Vec::new(),
            type_ahead: String::new(),
            type_ahead_at: None,
            type_ahead_serial: 0,
            path_edit_fresh: false,
            pending_dir_refresh: false,
            next_request: 0,
            next_operation: 0,
            thumb_queue: VecDeque::new(),
            thumb_order: VecDeque::new(),
            thumb_worker_running: false,
            thumb_last_notify: None,
            thumb_dirty: false,
            thumbs_dir: None,
            preview_request: 0,
            preview_pending: None,
            preview_cancel: None,
            preview_failed: None,
        };
        app.rebuild_places_fast();
        app.load_tab(0, cx);
        if let Some(watcher) = app.watcher.clone() {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let Some(changed) = watcher.take_changed() else {
                        continue;
                    };
                    if this
                        .update(cx, |app, cx| app.on_directory_changed(&changed, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            let list = cx.background_spawn(async { places::places() }).await;
            this.update(cx, |app, cx| {
                app.apply_places(list);
                cx.notify();
            })
            .ok();
        })
        .detach();
        app
    }

    fn rebuild_places(&mut self) {
        let list = places::places();
        self.apply_places(list);
    }

    fn rebuild_places_fast(&mut self) {
        let list = places::places_fast();
        self.apply_places(list);
    }

    fn apply_places(&mut self, mut list: Vec<Place>) {
        let insert_at = list
            .iter()
            .position(|place| matches!(place.kind, PlaceKind::Trash | PlaceKind::Root))
            .unwrap_or(list.len());
        let mut custom = Vec::new();
        for path in &self.pinned {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| path.display().to_string());
            custom.push(places::custom_place(
                &label,
                path.clone(),
                "home",
                PlaceKind::Pinned,
            ));
        }
        for path in &self.favorites {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| path.display().to_string());
            custom.push(places::custom_place(
                &label,
                path.clone(),
                "checkmark_circle",
                PlaceKind::Favorite,
            ));
        }
        for (offset, place) in custom.into_iter().enumerate() {
            list.insert(insert_at + offset, place);
        }
        self.places = list;
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    #[allow(dead_code)]
    pub fn cached_entries(&self, path: &Path) -> Option<&Vec<Entry>> {
        self.tab().folder_cache.get(path)
    }

    pub(crate) fn rebuild_visible(&mut self, tab_ix: usize) {
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        if tab.filter.trim().is_empty() && tab.searching {
            tab.cancel_search();
            tab.searching = false;
            tab.search_loading = false;
            tab.search_truncated = false;
            if let Some(folder) = tab.folder_entries.take() {
                tab.entries = folder;
            } else {
                tab.entries.clear();
            }
        }
        tab.visible = if tab.searching {
            (0..tab.entries.len())
                .filter(|&i| tab.show_hidden || !tab.entries[i].hidden)
                .collect()
        } else {
            fs::visible_indices(&tab.entries, &tab.filter, tab.show_hidden)
        };
        if tab.anchor.is_some_and(|a| a >= tab.visible.len()) {
            tab.anchor = None;
        }
        if tab.focus.is_some_and(|f| f >= tab.visible.len()) {
            tab.focus = None;
        }
    }

    pub(crate) fn finish_load(&mut self, tab_ix: usize) {
        if tab_ix == self.active {
            self.marquee.borrow_mut().take();
        }
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        if !tab.searching {
            fs::sort_entries_with(
                &mut tab.entries,
                tab.sort_key,
                tab.sort_asc,
                tab.folders_first,
            );
        }
        let existing: HashSet<PathBuf> = tab.entries.iter().map(|e| e.path.clone()).collect();
        if let Some(pending) = tab.pending_select.take() {
            tab.selected = pending
                .into_iter()
                .filter(|p| existing.contains(p))
                .collect();
        } else {
            tab.selected.retain(|p| existing.contains(p));
        }
        self.rebuild_visible(tab_ix);
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        if tab.anchor.is_some_and(|a| a >= tab.visible.len()) {
            tab.anchor = None;
        }
        if tab.focus.is_some_and(|f| f >= tab.visible.len()) {
            tab.focus = None;
        }
        let pending_focus = tab.pending_focus.take();
        let pending_scroll = tab.pending_scroll.take();
        let focus_ix = pending_focus.as_ref().and_then(|path| {
            tab.visible
                .iter()
                .position(|&i| tab.entries[i].path == *path)
        });
        if let Some(ix) = focus_ix {
            tab.focus = Some(ix);
            if tab.anchor.is_none() {
                tab.anchor = Some(ix);
            }
        }
        let first_selected = tab
            .visible
            .iter()
            .position(|&i| tab.selected.contains(&tab.entries[i].path));
        match first_selected {
            Some(ix) => {
                if tab.focus.is_none() {
                    tab.focus = Some(ix);
                }
                if tab.anchor.is_none() {
                    tab.anchor = Some(ix);
                }
                if let Some(offset) = pending_scroll {
                    tab.restore_scroll.set(Some(offset.max(0.0)));
                } else {
                    scroll_to_index(tab, ix);
                }
            }
            None => {
                if focus_ix.is_none() {
                    tab.anchor = None;
                    tab.focus = None;
                }
                if let Some(offset) = pending_scroll {
                    tab.restore_scroll.set(Some(offset.max(0.0)));
                }
            }
        }
    }

    fn sync_watcher(&mut self) {
        if let Some(watcher) = self.watcher.as_ref() {
            let path = self.tabs.get(self.active).map(|tab| tab.path.clone());
            watcher.watch(path);
        }
    }

    pub(crate) fn on_directory_changed(&mut self, changed: &Path, cx: &mut Context<Self>) {
        if self.tab().path.as_path() != changed {
            return;
        }
        let marquee_active = self.marquee.borrow().is_some();
        if self.rename.is_some() || self.path_edit.is_some() || marquee_active {
            self.pending_dir_refresh = true;
            return;
        }
        self.refresh_tab_from_disk(self.active, cx);
    }

    fn refresh_tab_from_disk(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        let (focus_path, searching, offset) = {
            let Some(tab) = self.tabs.get(tab_ix) else {
                return;
            };
            let focus = tab.focus.and_then(|ix| {
                tab.visible
                    .get(ix)
                    .and_then(|&entry_ix| tab.entries.get(entry_ix))
                    .map(|entry| entry.path.clone())
            });
            let offset = (-f32::from(tab.list.scroll_px_offset_for_scrollbar().y)).max(0.0);
            (focus, !tab.filter.trim().is_empty(), offset)
        };
        if searching {
            self.refresh_folder_cache(tab_ix, cx);
            cx.notify();
            return;
        }
        if let Some(tab) = self.tabs.get_mut(tab_ix) {
            tab.pending_scroll = Some(offset);
            tab.pending_focus = focus_path;
            tab.anchor = None;
        }
        self.load_tab_force(tab_ix, cx);
        cx.notify();
    }

    fn refresh_if_dir_changed(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(tab_ix) else {
            return;
        };
        if !tab.filter.trim().is_empty() {
            return;
        }
        let path = tab.path.clone();
        let mtime = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok();
        if mtime.is_some() && mtime == tab.dir_mtime.get() {
            return;
        }
        self.refresh_tab_from_disk(tab_ix, cx);
    }

    pub(crate) fn load_tab(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        self.load_tab_inner(tab_ix, true, cx);
    }

    fn load_tab_force(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        self.load_tab_inner(tab_ix, false, cx);
    }

    fn load_tab_inner(&mut self, tab_ix: usize, use_cache: bool, cx: &mut Context<Self>) {
        if tab_ix == self.active {
            self.reset_pointer_state();
            if let Some(path) = self.tabs.get(tab_ix).map(|tab| tab.path.clone()) {
                self.sync_thumbs_dir(&path, cx);
                self.sync_watcher();
            }
        }
        let searching = self
            .tabs
            .get(tab_ix)
            .is_some_and(|tab| !tab.filter.trim().is_empty());
        if searching {
            self.refresh_folder_cache(tab_ix, cx);
            return;
        }
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        let path = tab.path.clone();
        let cached = if use_cache {
            tab.folder_cache.get(&path).cloned()
        } else {
            None
        };
        let pending_before = tab.pending_select.clone();
        let had_cache = cached.is_some();
        if let Some(entries) = cached {
            tab.entries = entries;
            tab.loading = false;
            tab.error = None;
            tab.searching = false;
            tab.search_loading = false;
            tab.search_truncated = false;
            tab.folder_entries = None;
            self.finish_load(tab_ix);
            if let Some(pending) = pending_before
                && let Some(tab) = self.tabs.get_mut(tab_ix)
            {
                let existing: HashSet<&PathBuf> =
                    tab.entries.iter().map(|entry| &entry.path).collect();
                if pending.iter().any(|path| !existing.contains(path)) {
                    tab.pending_select = Some(pending);
                }
            }
        } else {
            tab.loading = true;
            tab.error = None;
            tab.searching = false;
            tab.search_loading = false;
            tab.search_truncated = false;
            tab.folder_entries = None;
        }
        self.next_request += 1;
        let request = self.next_request;
        if let Some(tab) = self.tabs.get_mut(tab_ix) {
            tab.request = request;
        }
        let path_bg = path.clone();
        cx.spawn(async move |this, cx| {
            let (result, mtime) = cx
                .background_spawn(async move {
                    let entries = fs::list_dir(&path_bg);
                    let mtime = std::fs::metadata(&path_bg)
                        .and_then(|meta| meta.modified())
                        .ok();
                    (entries, mtime)
                })
                .await;
            this.update(cx, |app, cx| {
                let Some(tab) = app.tabs.get_mut(tab_ix) else {
                    return;
                };
                if tab.request != request {
                    return;
                }
                tab.loading = false;
                tab.dir_mtime.set(if result.is_ok() { mtime } else { None });
                match result {
                    Ok(mut entries) => {
                        fs::sort_entries_with(
                            &mut entries,
                            tab.sort_key,
                            tab.sort_asc,
                            tab.folders_first,
                        );
                        if had_cache && entries_equal(&tab.entries, &entries) {
                            tab.cache_folder(path.clone(), entries);
                            return;
                        }
                        if !tab.filter.trim().is_empty() {
                            if tab.searching {
                                tab.folder_entries = Some(entries);
                            } else {
                                tab.folder_entries = None;
                                tab.entries = entries;
                                tab.error = None;
                                app.finish_load(tab_ix);
                            }
                        } else {
                            tab.entries = entries;
                            tab.error = None;
                            app.finish_load(tab_ix);
                        }
                        if let Some(tab) = app.tabs.get_mut(tab_ix) {
                            let sorted = tab.entries.clone();
                            tab.cache_folder(path.clone(), sorted);
                        }
                        unsafe {
                            libc::malloc_trim(0);
                        }
                        cx.notify();
                    }
                    Err(error) => {
                        tab.remove_cached_folder(&path);
                        tab.entries.clear();
                        tab.visible.clear();
                        tab.selected.clear();
                        tab.anchor = None;
                        tab.focus = None;
                        tab.error = Some(error);
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn refresh_folder_cache(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        if tab.filter.trim().is_empty() {
            return;
        }
        let path = tab.path.clone();
        let path_bg = path.clone();
        tab.entries.clear();
        tab.visible.clear();
        tab.anchor = None;
        tab.focus = None;
        tab.search_loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { fs::list_dir(&path_bg) })
                .await;
            this.update(cx, |app, cx| {
                let mut refresh_current = false;
                let mut rerun_all = false;
                {
                    let Some(tab) = app.tabs.get_mut(tab_ix) else {
                        return;
                    };
                    if tab.path != path || tab.filter.trim().is_empty() {
                        return;
                    }
                    let query = tab.filter.trim().to_string();
                    match result {
                        Ok(entries) => {
                            if tab.search_scope == SearchScope::CurrentFolder && !query.is_empty() {
                                let location = tab.path.to_string_lossy().into_owned();
                                tab.entries = search::filter_entries(
                                    &entries,
                                    &query,
                                    tab.show_hidden,
                                    &location,
                                );
                                tab.searching = true;
                                tab.search_loading = false;
                                tab.search_truncated = false;
                                tab.error = None;
                                refresh_current = true;
                            } else {
                                rerun_all = true;
                            }
                            tab.folder_entries = Some(entries);
                        }
                        Err(_) => {
                            tab.folder_entries = None;
                            rerun_all = true;
                        }
                    }
                }
                if refresh_current {
                    app.finish_load(tab_ix);
                } else if rerun_all {
                    app.start_search_inner(tab_ix, 0, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn reload_active(&mut self, cx: &mut Context<Self>) {
        self.reset_pointer_state();
        self.status = None;
        self.rebuild_places_fast();
        let active = self.active;
        self.load_tab_force(active, cx);
        cx.notify();
    }

    fn refresh_places_async(&mut self, cx: &mut Context<Self>) {
        places::invalidate_gio_cache();
        cx.spawn(async move |this, cx| {
            let list = cx.background_spawn(async { places::places() }).await;
            this.update(cx, |app, cx| {
                app.apply_places(list);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.reset_pointer_state();
        self.status = None;
        self.rebuild_places_fast();
        let active = self.active;
        self.load_tab_force(active, cx);
        self.refresh_places_async(cx);
        cx.notify();
    }

    pub(crate) fn start_search(&mut self, tab_ix: usize, cx: &mut Context<Self>) {
        self.start_search_inner(tab_ix, 180, cx);
    }

    fn start_search_inner(&mut self, tab_ix: usize, delay_ms: u64, cx: &mut Context<Self>) {
        if tab_ix == self.active {
            self.marquee.borrow_mut().take();
        }
        let Some(tab) = self.tabs.get_mut(tab_ix) else {
            return;
        };
        tab.cancel_search();
        tab.search_request += 1;
        let request = tab.search_request;
        let query = tab.filter.trim().to_string();
        if query.is_empty() {
            tab.searching = false;
            tab.search_loading = false;
            tab.search_truncated = false;
            if let Some(folder) = tab.folder_entries.take() {
                tab.entries = folder;
            }
            self.rebuild_visible(tab_ix);
            return;
        }
        if !tab.searching && tab.folder_entries.is_none() {
            tab.folder_entries = Some(std::mem::take(&mut tab.entries));
            tab.visible.clear();
            tab.focus = None;
            tab.anchor = None;
        }
        let scope = tab.search_scope;
        let show_hidden = tab.show_hidden;
        let root = tab.path.clone();
        if scope == SearchScope::CurrentFolder {
            if let Some(folder) = tab.folder_entries.as_ref() {
                let location = root.to_string_lossy().into_owned();
                let matches = search::filter_entries(folder, &query, show_hidden, &location);
                tab.entries = matches;
                tab.searching = true;
                tab.search_loading = false;
                tab.search_truncated = false;
                tab.error = None;
                self.finish_load(tab_ix);
                return;
            }
            tab.search_loading = true;
            tab.error = None;
            let cancel = Arc::new(AtomicBool::new(false));
            tab.search_cancel = Some(cancel.clone());
            let root_bg = root.clone();
            let query_bg = query.clone();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        let folder = fs::list_dir(&root_bg)?;
                        let location = root_bg.to_string_lossy().into_owned();
                        Ok::<Vec<Entry>, String>(search::filter_entries(
                            &folder,
                            &query_bg,
                            show_hidden,
                            &location,
                        ))
                    })
                    .await;
                this.update(cx, |app, cx| {
                    let Some(tab) = app.tabs.get_mut(tab_ix) else {
                        return;
                    };
                    if tab.search_request != request
                        || tab.path != root
                        || tab.filter.trim() != query.as_str()
                    {
                        return;
                    }
                    tab.search_loading = false;
                    match result {
                        Ok(matches) => {
                            tab.entries = matches;
                            tab.searching = true;
                            tab.search_truncated = false;
                            tab.error = None;
                            app.finish_load(tab_ix);
                        }
                        Err(error) => {
                            tab.searching = true;
                            tab.entries.clear();
                            tab.error = Some(error);
                            app.finish_load(tab_ix);
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
            return;
        }
        tab.search_loading = true;
        tab.error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        tab.search_cancel = Some(cancel.clone());
        let options = SearchOptions {
            scope,
            show_hidden,
            max_results: search::MAX_RESULTS,
        };
        let root_bg = root.clone();
        let query_bg = query.clone();
        cx.spawn(async move |this, cx| {
            if delay_ms > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
            }
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let result = cx
                .background_spawn(async move {
                    search::search_dir(&root_bg, &query_bg, &options, &cancel)
                })
                .await;
            this.update(cx, |app, cx| {
                let Some(tab) = app.tabs.get_mut(tab_ix) else {
                    return;
                };
                if tab.search_request != request
                    || tab.path != root
                    || tab.filter.trim() != query.as_str()
                {
                    return;
                }
                tab.search_loading = false;
                match result {
                    Ok(outcome) if !outcome.cancelled => {
                        tab.entries = outcome.entries;
                        tab.searching = true;
                        tab.search_truncated = outcome.truncated;
                        tab.error = None;
                        app.finish_load(tab_ix);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        tab.searching = true;
                        tab.entries.clear();
                        tab.error = Some(error);
                        app.finish_load(tab_ix);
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

    pub(crate) fn set_search_cursor_from_click(
        &mut self,
        x: f32,
        max_chars: usize,
        was_active: bool,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tab();
        let text = &tab.filter;
        let total = text.chars().count();
        let cursor = self.search_cursor.min(text.len());
        let cursor_char = text[..cursor].chars().count().min(total);
        let max_chars = max_chars.max(1);
        let start_char = if !was_active || total <= max_chars || cursor_char < max_chars {
            0
        } else if cursor_char >= total.saturating_sub(1) {
            total - max_chars
        } else {
            (cursor_char - max_chars / 2).min(total - max_chars)
        };
        let offset = if x <= 0.0 {
            0
        } else {
            (x / 7.2).round() as usize
        };
        let click_char = (start_char + offset).min(total);
        let byte = text
            .char_indices()
            .nth(click_char)
            .map(|(byte, _)| byte)
            .unwrap_or(text.len());
        self.search_cursor = byte;
        self.search_selection = None;
        self.search_active = true;
        cx.notify();
    }

    pub(crate) fn set_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        let active = self.active;
        let Some(tab) = self.tabs.get_mut(active) else {
            return;
        };
        tab.filter = query;
        self.start_search(active, cx);
        cx.notify();
    }

    pub(crate) fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.marquee.borrow_mut().take();
        let active = self.active;
        let Some(tab) = self.tabs.get_mut(active) else {
            return;
        };
        tab.cancel_search();
        tab.filter.clear();
        tab.searching = false;
        tab.search_loading = false;
        tab.search_truncated = false;
        self.search_cursor = 0;
        self.search_selection = None;
        if let Some(folder) = tab.folder_entries.take() {
            tab.entries = folder;
            self.finish_load(active);
        } else {
            self.load_tab(active, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_search_scope(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        let active = self.active;
        self.tab_mut().search_scope = scope;
        self.settings.search_scope = scope;
        save_settings(&self.settings);
        self.menus.clear();
        if !self.tab().filter.trim().is_empty() {
            self.start_search(active, cx);
        }
        cx.notify();
    }

    pub(crate) fn begin_search(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_type_ahead();
        if !self.search_active {
            self.search_cursor = self.tab().filter.len();
            self.search_selection = None;
        }
        self.search_active = true;
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn begin_path_edit(&mut self, cx: &mut Context<Self>) {
        let text = self.tab().path.display().to_string();
        self.begin_path_edit_with(text, true, cx);
    }

    fn begin_path_edit_with(&mut self, text: String, fresh: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_type_ahead();
        self.path_edit = Some(PathEdit::new_with_selection(text, fresh));
        self.path_edit_fresh = fresh;
        self.search_active = false;
        self.search_selection = None;
        self.tab_panel = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn path_edit_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.path_edit.is_none() {
            self.begin_path_edit(cx);
            return;
        }
        let x = self.path_edit_x(event.position.x);
        let changed = self
            .path_edit
            .as_mut()
            .map(|edit| edit.mouse_down_at(x, event.modifiers.shift, event.click_count))
            .unwrap_or(false);
        self.path_edit_fresh = false;
        if changed {
            cx.notify();
        }
    }

    fn path_edit_x(&self, position_x: Pixels) -> f32 {
        let Some(edit) = self.path_edit.as_ref() else {
            return 0.0;
        };
        let bounds = edit.text_bounds.get();
        if f32::from(bounds.size.width) > 0.0 {
            f32::from(position_x) - f32::from(bounds.origin.x)
        } else {
            f32::from(position_x) - f32::from(self.address_bounds.get().origin.x) - 8.0
        }
    }

    pub(crate) fn path_edit_mouse_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if self
            .path_edit
            .as_ref()
            .is_none_or(|edit| edit.drag_anchor.is_none())
        {
            return;
        }
        let x = self.path_edit_x(event.position.x);
        if let Some(edit) = self.path_edit.as_mut()
            && edit.mouse_drag_at(x)
        {
            cx.notify();
        }
    }

    pub(crate) fn path_edit_mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.path_edit.as_mut()
            && edit.mouse_up()
        {
            cx.notify();
        }
    }

    fn refresh_path_completion(&mut self, auto_inline: bool, cx: &mut Context<Self>) {
        let home = places::home_dir();
        let show_hidden = self.tab().show_hidden;
        let Some(edit) = self.path_edit.as_mut() else {
            return;
        };
        if edit.text.is_empty() || edit.cursor != edit.text.len() || edit.selection.is_some() {
            edit.completion = None;
            return;
        }
        let Some(completion) = path_completion::complete_path(&edit.text, &home, show_hidden)
        else {
            edit.completion = None;
            return;
        };
        if auto_inline
            && !completion.typed.is_empty()
            && let Some(suffix) = path_completion::inline_suffix(&completion)
        {
            let old_len = edit.text.len();
            edit.text.push_str(&suffix);
            edit.cursor = edit.text.len();
            edit.selection = Some((old_len, edit.text.len()));
        }
        edit.completion = Some(completion);
        cx.notify();
    }

    fn path_completion_move(&mut self, step: isize, cx: &mut Context<Self>) {
        let home = places::home_dir();
        let show_hidden = self.tab().show_hidden;
        let Some(edit) = self.path_edit.as_mut() else {
            return;
        };
        if edit.text.is_empty() || edit.cursor != edit.text.len() {
            edit.completion = None;
            return;
        }
        if edit.completion.is_none() {
            let Some(completion) = path_completion::complete_path(&edit.text, &home, show_hidden)
            else {
                return;
            };
            edit.completion = Some(completion);
        }
        let Some(completion) = edit.completion.as_mut() else {
            return;
        };
        let len = completion.suggestions.len();
        if len == 0 {
            return;
        }
        let next = match (completion.selected, step > 0) {
            (None, true) => 0,
            (None, false) => len - 1,
            (Some(ix), true) => (ix + 1) % len,
            (Some(ix), false) => (ix + len - 1) % len,
        };
        completion.selected = Some(next);
        cx.notify();
    }

    pub(crate) fn path_completion_hover(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(edit) = self.path_edit.as_mut() else {
            return;
        };
        let Some(completion) = edit.completion.as_mut() else {
            return;
        };
        if ix < completion.suggestions.len() && completion.selected != Some(ix) {
            completion.selected = Some(ix);
            cx.notify();
        }
    }

    fn path_completion_tab(&mut self, cx: &mut Context<Self>) {
        let home = places::home_dir();
        let show_hidden = self.tab().show_hidden;
        let Some(edit) = self.path_edit.as_mut() else {
            return;
        };
        if edit.text.is_empty() || edit.cursor != edit.text.len() {
            edit.completion = None;
            return;
        }
        self.path_edit_fresh = false;
        if edit.completion.is_none()
            && let Some(completion) = path_completion::complete_path(&edit.text, &home, show_hidden)
        {
            edit.completion = Some(completion);
        }
        let Some(completion) = edit.completion.clone() else {
            return;
        };
        if completion.suggestions.is_empty() || completion.typed.is_empty() {
            edit.completion = None;
            return;
        }
        if let Some(ix) = completion.selected {
            edit.text = path_completion::apply_suggestion(&completion, ix);
            edit.cursor = edit.text.len();
            edit.selection = None;
            edit.completion = None;
            cx.notify();
            return;
        }
        if edit.selection.is_some() {
            edit.selection = None;
            edit.cursor = edit.text.len();
            if completion.suggestions.len() <= 1 {
                edit.completion = None;
            }
            cx.notify();
            return;
        }
        edit.text = path_completion::apply_suggestion(&completion, 0);
        edit.cursor = edit.text.len();
        edit.selection = None;
        edit.completion = None;
        cx.notify();
    }

    pub(crate) fn path_completion_click(
        &mut self,
        ix: usize,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(completion) = self
            .path_edit
            .as_ref()
            .and_then(|edit| edit.completion.clone())
        else {
            return;
        };
        if ix >= completion.suggestions.len() {
            return;
        }
        let text = path_completion::apply_suggestion(&completion, ix);
        if let Some(edit) = self.path_edit.as_mut() {
            edit.text = text;
            edit.cursor = edit.text.len();
            edit.selection = None;
            edit.completion = None;
        }
        self.path_edit_fresh = false;
        cx.notify();
        if click_count >= 2 {
            self.commit_path_edit(cx);
        }
    }

    fn path_completion_confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(completion) = self
            .path_edit
            .as_ref()
            .and_then(|edit| edit.completion.clone())
        {
            if let Some(ix) = completion.selected {
                let text = path_completion::apply_suggestion(&completion, ix);
                if let Some(edit) = self.path_edit.as_mut() {
                    edit.text = text;
                    edit.cursor = edit.text.len();
                    edit.selection = None;
                    edit.completion = None;
                }
            } else if let Some(edit) = self.path_edit.as_mut() {
                edit.selection = None;
                edit.cursor = edit.text.len();
                edit.completion = None;
            }
        }
        self.commit_path_edit(cx);
    }

    fn path_completion_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(completion) = self
            .path_edit
            .as_mut()
            .and_then(|edit| edit.completion.take())
        else {
            return false;
        };
        if let Some(edit) = self.path_edit.as_mut() {
            edit.text = completion.base_text();
            edit.cursor = edit.text.len();
            edit.selection = None;
        }
        self.path_edit_fresh = false;
        cx.notify();
        true
    }

    fn commit_path_edit(&mut self, cx: &mut Context<Self>) {
        self.path_edit_fresh = false;
        let Some(edit) = self.path_edit.take() else {
            return;
        };
        let text = edit.text;
        let trimmed = text.trim().trim_matches('"').trim();
        if trimmed.is_empty() {
            cx.notify();
            return;
        }
        let path = ops::resolve_path_input(trimmed, &places::home_dir());
        self.navigate_to(path, cx);
    }

    pub(crate) fn cancel_path_edit(&mut self, cx: &mut Context<Self>) {
        if self.path_edit.take().is_some() {
            self.path_edit_fresh = false;
            self.flush_pending_dir_refresh(cx);
            cx.notify();
        }
    }

    pub(crate) fn blur_search(&mut self, cx: &mut Context<Self>) {
        if self.search_active {
            self.search_active = false;
            self.search_selection = None;
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn focus_search(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.path_edit = None;
        self.path_edit_fresh = false;
        if !self.search_active {
            self.search_cursor = self.tab().filter.len();
            self.search_selection = None;
        }
        self.search_active = true;
        self.menus.clear();
        cx.notify();
    }

    fn flush_pending_dir_refresh(&mut self, cx: &mut Context<Self>) {
        if !self.pending_dir_refresh {
            return;
        }
        if self.rename.is_some() || self.path_edit.is_some() || self.marquee.borrow().is_some() {
            return;
        }
        self.pending_dir_refresh = false;
        self.refresh_tab_from_disk(self.active, cx);
    }

    pub(crate) fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        let text = rename.final_name();
        let original = rename
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if text.is_empty() || text == original {
            self.flush_pending_dir_refresh(cx);
            cx.notify();
            return;
        }
        match ops::rename(&rename.path, &text) {
            Ok(new_path) => {
                self.pending_dir_refresh = false;
                self.status = None;
                self.push_undo(UndoAction::Rename {
                    from: rename.path.clone(),
                    to: new_path.clone(),
                });
                let mut pending = HashSet::new();
                pending.insert(new_path);
                self.tab_mut().pending_select = Some(pending);
                self.reload_active(cx);
            }
            Err(error) => {
                self.status = Some(error);
                self.rename = Some(rename);
            }
        }
        cx.notify();
    }

    pub(crate) fn begin_column_resize(&mut self, column: ColumnId, start_width: f32, start_x: f32) {
        self.column_drag = Some(ColumnDragStart {
            column,
            start_x,
            start_width,
        });
    }

    pub(crate) fn update_column_resize(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(drag) = self.column_drag else {
            return;
        };
        let width = drag.start_width + (x - drag.start_x);
        let previous = self.column_widths;
        self.column_widths.set(drag.column, width);
        if self.column_widths != previous {
            cx.notify();
        }
    }

    pub(crate) fn set_h_scroll(&mut self, value: f32, cx: &mut Context<Self>) {
        let max = self.h_scroll_max.get();
        let value = if value.is_finite() {
            value.clamp(0.0, max)
        } else {
            0.0
        };
        let tab = self.tab_mut();
        if (tab.h_scroll - value).abs() > 0.01 {
            tab.h_scroll = value;
            cx.notify();
        }
    }

    pub(crate) fn scroll_horizontal(&mut self, delta: f32, cx: &mut Context<Self>) -> bool {
        if self.tab().view_mode != ViewMode::Details {
            return false;
        }
        let max = self.h_scroll_max.get();
        if max <= 0.5 || !delta.is_finite() {
            return false;
        }
        let tab = self.tab_mut();
        let current = tab.h_scroll.clamp(0.0, max);
        let next = (current - delta).clamp(0.0, max);
        if (next - tab.h_scroll).abs() > 0.01 {
            tab.h_scroll = next;
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn rename_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        let Some(rename) = self.rename.as_mut() else {
            return;
        };
        if rename.mouse_down_at(x, y, event.modifiers.shift, event.click_count) {
            cx.notify();
        }
    }

    pub(crate) fn rename_mouse_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        let Some(rename) = self.rename.as_mut() else {
            return;
        };
        if rename.mouse_drag_at(x, y) {
            cx.notify();
        }
    }

    pub(crate) fn rename_mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.rename.as_mut()
            && rename.mouse_up()
        {
            cx.notify();
        }
    }

    pub(crate) fn begin_rename(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        if self.rename.is_some() {
            self.finish_rename(cx);
            return;
        }
        let tab = self.tab();
        let Some(&ix) = tab
            .visible
            .iter()
            .find(|&&i| tab.selected.contains(&tab.entries[i].path))
        else {
            return;
        };
        let path = tab.entries[ix].path.clone();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let is_dir = path.is_dir();
        let show_extensions = self.tab().show_extensions;
        let view_mode = self.tab().view_mode;
        let tab = self.tab_mut();
        tab.selected.clear();
        tab.selected.insert(path.clone());
        tab.anchor = Some(ix);
        tab.focus = Some(ix);
        let mut rename = RenameState::new(path, name, is_dir, show_extensions);
        rename.apply_view_mode(view_mode);
        self.rename = Some(rename);
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.path_edit = None;
        self.path_edit_fresh = false;
        cx.notify();
    }

    pub(crate) fn navigate_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.navigate_to_inner(path, None, cx);
    }

    pub(crate) fn navigate_to_selection(
        &mut self,
        path: PathBuf,
        pending: HashSet<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.navigate_to_inner_pending(path, Some(pending), cx);
    }

    fn navigate_to_inner(
        &mut self,
        path: PathBuf,
        select: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let pending = select.map(|select| {
            let mut pending = HashSet::new();
            pending.insert(select);
            pending
        });
        self.navigate_to_inner_pending(path, pending, cx);
    }

    fn navigate_to_inner_pending(
        &mut self,
        path: PathBuf,
        pending: Option<HashSet<PathBuf>>,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        let raw = path.to_string_lossy().into_owned();
        let expanded = if raw == "~"
            || raw.starts_with("~/")
            || raw.starts_with("file://")
            || raw.starts_with('"')
        {
            ops::resolve_path_input(&raw, &places::home_dir())
        } else {
            path.clone()
        };
        let joined = if expanded.is_relative() {
            places::home_dir().join(expanded)
        } else {
            expanded
        };
        let path = normalize_path(&joined);
        if path == places::trash_dir() {
            let _ = std::fs::create_dir_all(&path);
        }
        if path.is_file() {
            if self.picker.is_some() {
                self.open_picker_path(&path, cx);
            } else {
                self.open_file_path(&path, cx);
            }
            return;
        }
        if !path.is_dir() {
            self.status = Some(format!("No se encontró: {}", path.display()));
            cx.notify();
            return;
        }
        self.status = None;
        self.type_ahead.clear();
        self.type_ahead_at = None;
        self.save_history_state();
        let tab = self.tab_mut();
        tab.cancel_search();
        tab.path = path.clone();
        tab.filter.clear();
        tab.searching = false;
        tab.search_loading = false;
        tab.search_truncated = false;
        tab.folder_entries = None;
        tab.entries.clear();
        tab.visible.clear();
        tab.loading = true;
        tab.selected.clear();
        tab.anchor = None;
        tab.focus = None;
        tab.pending_select = None;
        tab.pending_focus = None;
        tab.pending_scroll = None;
        tab.error = None;
        reset_scroll(tab);
        tab.history.truncate(tab.history_pos + 1);
        if tab.history.last().map(|entry| &entry.path) != Some(&path) {
            tab.history.push(HistoryEntry::new(path));
            tab.history_pos = tab.history.len() - 1;
        }
        if let Some(pending) = pending {
            if let Some(entry) = tab.history.get_mut(tab.history_pos) {
                for path in &pending {
                    entry.selected.insert(path.clone());
                }
            }
            tab.pending_select = Some(pending);
        }
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.menus.clear();
        self.open_with = None;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    fn save_history_state(&mut self) {
        let tab = self.tab_mut();
        let Some(entry) = tab.history.get_mut(tab.history_pos) else {
            return;
        };
        if entry.path != tab.path {
            return;
        }
        entry.selected = tab.selected.clone();
        entry.scroll_offset = (-f32::from(tab.list.scroll_px_offset_for_scrollbar().y)).max(0.0);
        entry.focus = tab.focus.and_then(|ix| {
            tab.visible
                .get(ix)
                .map(|&entry_ix| tab.entries[entry_ix].path.clone())
        });
    }

    fn history_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        self.save_history_state();
        let target = {
            let tab = self.tab_mut();
            history_step_state(&mut tab.history, &mut tab.history_pos, forward)
        };
        if target.is_none() {
            return;
        }
        self.history_apply(cx);
    }

    fn go_history_index(&mut self, index: usize, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        self.save_history_state();
        if index >= self.tab().history.len() {
            return;
        }
        let path = self.tab().history[index].path.clone();
        if !path.is_dir() {
            self.status = Some(format!("No se encontró: {}", path.display()));
            cx.notify();
            return;
        }
        self.tab_mut().history_pos = index;
        self.history_apply(cx);
    }

    fn history_apply(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .tab()
            .history
            .get(self.tab().history_pos)
            .map(|e| e.path.clone())
        else {
            return;
        };
        self.status = None;
        self.type_ahead.clear();
        self.type_ahead_at = None;
        let restored = self.tab().history.get(self.tab().history_pos).cloned();
        {
            let tab = self.tab_mut();
            tab.path = path;
            tab.cancel_search();
            tab.filter.clear();
            tab.searching = false;
            tab.search_loading = false;
            tab.search_truncated = false;
            tab.folder_entries = None;
            tab.entries.clear();
            tab.visible.clear();
            tab.loading = true;
            tab.selected = restored
                .as_ref()
                .map(|entry| entry.selected.clone())
                .unwrap_or_default();
            tab.anchor = None;
            tab.focus = None;
            tab.pending_select = None;
            tab.pending_focus = restored.as_ref().and_then(|entry| entry.focus.clone());
            tab.pending_scroll = restored.as_ref().map(|entry| entry.scroll_offset);
            tab.error = None;
            reset_scroll(tab);
        }
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.menus.clear();
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        self.history_step(false, cx);
    }

    pub(crate) fn go_forward(&mut self, cx: &mut Context<Self>) {
        self.history_step(true, cx);
    }

    pub(crate) fn go_up(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.navigate_to(places::home_dir(), cx);
            return;
        }
        let current = self.tab().path.clone();
        let Some(parent) = current.parent().map(Path::to_path_buf) else {
            return;
        };
        self.navigate_to_inner(parent, Some(current), cx);
    }

    pub(crate) fn in_trash(&self) -> bool {
        self.tab().path.starts_with(places::trash_dir())
    }

    fn trash_blocked(&mut self, cx: &mut Context<Self>) {
        self.status = Some("Esta operación no está disponible en la Papelera de reciclaje".into());
        cx.notify();
    }

    pub(crate) fn open_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        if path.starts_with(places::trash_dir()) && path != places::trash_dir() {
            return;
        }
        if self.picker.is_some() {
            self.open_picker_path(path, cx);
            return;
        }
        if path.is_dir() {
            self.navigate_to(path.to_path_buf(), cx);
        } else {
            self.open_file_path(path, cx);
        }
    }

    fn open_file_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        if is_executable_file(path) {
            self.execute_path(path, cx);
        } else {
            self.open_with_default_app(path, cx);
        }
    }

    fn execute_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        match ops::run_program(path) {
            Ok(()) => self.status = None,
            Err(error) => self.status = Some(error),
        }
        cx.notify();
    }

    fn run_uca_action(
        &mut self,
        action: &UcaAction,
        files: &[PathBuf],
        working_dir: &Path,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let command = uca::expand_command(&action.command, files);
        if command.trim().is_empty() {
            self.status = Some(format!(
                "Error: la acción «{}» no tiene un comando configurado",
                action.name
            ));
            cx.notify();
            return;
        }
        let dir = if working_dir.is_dir() {
            working_dir.to_path_buf()
        } else {
            self.tab().path.clone()
        };
        match ops::run_shell_command(&command, &dir) {
            Ok(()) => self.status = None,
            Err(error) => self.status = Some(format!("Error: {error}")),
        }
        cx.notify();
    }

    pub(crate) fn open_with_default_app(&mut self, path: &Path, cx: &mut Context<Self>) {
        let mut child = match openwith::spawn_default(path) {
            Ok(child) => child,
            Err(error) => {
                self.report_open_failure(path, error, cx);
                return;
            }
        };
        let path = path.to_path_buf();
        self.status = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let check_path = path.clone();
            let result = cx
                .background_spawn(async move {
                    let status = child.wait();
                    openwith::check_default_status(status, &check_path)
                })
                .await;
            this.update(cx, |app, cx| {
                if let Err(error) = result {
                    app.report_open_failure(&path, error, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn report_open_failure(&mut self, path: &Path, error: String, cx: &mut Context<Self>) {
        self.status = Some(error);
        self.open_with_dialog(path.to_path_buf(), cx);
        cx.notify();
    }

    pub(crate) fn open_selected(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            return;
        }
        let paths = self.selected_paths();
        if let Some((kind, directory)) = self
            .picker
            .as_ref()
            .map(|picker| (picker.request.kind, picker.request.directory))
        {
            match kind {
                PickerKind::SaveFile | PickerKind::SaveFiles => {
                    self.accept_picker(cx);
                    return;
                }
                PickerKind::OpenFile => {
                    if directory {
                        let dirs: Vec<PathBuf> =
                            paths.iter().filter(|path| path.is_dir()).cloned().collect();
                        if dirs.len() == 1 {
                            self.navigate_to(dirs[0].clone(), cx);
                        } else {
                            self.accept_picker(cx);
                        }
                        return;
                    }
                    if paths.len() == 1 && paths[0].is_dir() {
                        self.navigate_to(paths[0].clone(), cx);
                        return;
                    }
                    if !paths.is_empty() {
                        self.accept_picker(cx);
                    }
                    return;
                }
            }
        }
        match paths.len() {
            0 => {}
            1 => self.open_path(&paths[0], cx),
            _ => {
                for path in paths {
                    if path.is_dir() {
                        self.open_in_new_window(path, cx);
                    } else {
                        self.open_file_path(&path, cx);
                    }
                }
            }
        }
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

    #[allow(dead_code)]
    pub fn is_cut(&self, path: &Path) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|clip| clip.cut && clip.paths.iter().any(|candidate| candidate == path))
    }

    fn after_create(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let is_dir = path.is_dir();
        let content = if is_dir {
            Vec::new()
        } else {
            std::fs::read(&path).unwrap_or_default()
        };
        self.push_undo(UndoAction::Created {
            path: path.clone(),
            is_dir,
            content,
        });
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let show_extensions = self.tab().show_extensions;
        let view_mode = self.tab().view_mode;
        let mut rename = RenameState::new(path.clone(), name, is_dir, show_extensions);
        rename.apply_view_mode(view_mode);
        self.rename = Some(rename);
        self.status = None;
        let mut pending = HashSet::new();
        pending.insert(path);
        self.tab_mut().pending_select = Some(pending);
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    fn ensure_not_searching(&mut self, cx: &mut Context<Self>) {
        if !self.tab().filter.trim().is_empty() {
            self.clear_search(cx);
        }
    }

    pub(crate) fn new_folder(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_folder(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn new_from_template(&mut self, template: PathBuf, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let Some(name) = template
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            self.status = Some("Error: la plantilla no es válida".into());
            cx.notify();
            return;
        };
        if std::fs::metadata(&template).is_err() {
            self.status = Some(format!("Error: la plantilla «{name}» ya no existe"));
            cx.notify();
            return;
        }
        let dir = self.tab().path.clone();
        let is_dir = template.is_dir();
        let dest = templates::unique_destination(&dir, &name, is_dir);
        match templates::copy_template(&template, &dest) {
            Ok(()) => self.after_create(dest, cx),
            Err(error) => {
                self.status = Some(format!("Error: {error}"));
                cx.notify();
            }
        }
    }

    pub(crate) fn new_file(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_text_file(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn new_csv_file(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_csv_file(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn new_markdown_file(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_markdown_file(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn new_json_file(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_json_file(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn new_zip_file(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_zip_file(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn new_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let dir = self.tab().path.clone();
        match ops::new_shortcut(&dir) {
            Ok(path) => self.after_create(path, cx),
            Err(error) => {
                self.status = Some(error);
                cx.notify();
            }
        }
    }

    fn run_archive_task<F>(&mut self, label: &'static str, cx: &mut Context<Self>, task: F)
    where
        F: FnOnce(archive::ProgressHandle) -> Result<(), String> + Send + 'static,
    {
        let progress = archive::progress_handle();
        let progress_task = progress.clone();
        self.next_operation += 1;
        let operation_id = self.next_operation;
        self.status = Some(label.to_string());
        self.progress = Some(OperationProgress {
            id: operation_id,
            label: label.to_string(),
            done: 0,
            total: 0,
            current: String::new(),
        });
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                let (done, total, current) = match progress.lock() {
                    Ok(state) => (state.done, state.total, state.current.clone()),
                    Err(_) => (0, 0, String::new()),
                };
                let finished = this
                    .update(cx, |app, cx| {
                        let active = app
                            .progress
                            .as_ref()
                            .is_some_and(|op| op.id == operation_id);
                        if active {
                            if let Some(op) = app.progress.as_mut() {
                                op.done = done;
                                op.total = total;
                                op.current = current;
                            }
                            if let Some(op) = app.progress.as_ref() {
                                let mut text = op.label.clone();
                                if let Some(percent) = op
                                    .done
                                    .min(op.total)
                                    .saturating_mul(100)
                                    .checked_div(op.total)
                                {
                                    text.push_str(&format!(
                                        " {percent}% ({}/{})",
                                        op.done, op.total
                                    ));
                                }
                                app.status = Some(text);
                            }
                            cx.notify();
                        }
                        !active
                    })
                    .unwrap_or(true);
                if finished {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { task(progress_task) })
                .await;
            this.update(cx, |app, cx| {
                if app
                    .progress
                    .as_ref()
                    .is_some_and(|op| op.id == operation_id)
                {
                    app.progress = None;
                    app.status = result_status(result);
                    let active = app.active;
                    app.load_tab_force(active, cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn compress_selection(&mut self, cx: &mut Context<Self>) {
        self.compress_selection_as(ArchiveFormat::Zip, cx);
    }

    pub(crate) fn compress_selection_tar_gz(&mut self, cx: &mut Context<Self>) {
        self.compress_selection_as(ArchiveFormat::TarGz, cx);
    }

    pub(crate) fn compress_selection_tar(&mut self, cx: &mut Context<Self>) {
        self.compress_selection_as(ArchiveFormat::Tar, cx);
    }

    pub(crate) fn compress_selection_7z(&mut self, cx: &mut Context<Self>) {
        self.compress_selection_as(ArchiveFormat::SevenZ, cx);
    }

    fn compress_selection_as(&mut self, format: ArchiveFormat, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let dir = self.tab().path.clone();
        self.run_archive_task("Comprimiendo…", cx, move |progress| {
            archive::compress(&dir, &paths, format, &progress)?;
            Ok(())
        });
    }

    pub(crate) fn extract_selection(
        &mut self,
        archive_path: PathBuf,
        here: bool,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let label = if here {
            "Extrayendo aquí…"
        } else {
            "Extrayendo…"
        };
        self.run_archive_task(label, cx, move |progress| {
            if here {
                archive::extract_here(&archive_path, &progress)?;
            } else {
                archive::extract_all(&archive_path, &progress)?;
            }
            Ok(())
        });
    }

    pub(crate) fn open_properties(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        match props::collect(&path) {
            Ok(info) => {
                let is_dir = info.is_dir;
                let is_symlink = info.is_symlink;
                let link_target = info
                    .link_target
                    .as_ref()
                    .map(|target| target.display().to_string());
                let link_status = if is_symlink {
                    Some(if info.link_valid {
                        if info.link_target_is_dir {
                            "Válido (carpeta)".to_string()
                        } else {
                            "Válido (archivo)".to_string()
                        }
                    } else {
                        "Roto (el destino no existe)".to_string()
                    })
                } else {
                    None
                };
                let cancel = Arc::new(AtomicBool::new(false));
                let is_drive = path == Path::new("/") || places::is_mount_point(&path);
                let (free_space, total_space) = if is_drive {
                    match places::free_space(&path) {
                        Some((free, total)) => (Some(free), Some(total)),
                        None => (None, None),
                    }
                } else {
                    (None, None)
                };
                self.properties = Some(PropertiesState {
                    path: path.clone(),
                    name: info.name,
                    kind: info.kind,
                    location: info.location,
                    size: info.size,
                    modified: info.modified,
                    created: info.created,
                    accessed: info.accessed,
                    mode: info.mode,
                    edit_mode: info.mode,
                    icon: info.icon,
                    owner: info.owner,
                    owner_id: info.owner_id,
                    group: info.group,
                    group_id: info.group_id,
                    is_dir,
                    is_symlink,
                    link_target,
                    link_status,
                    items: None,
                    files: None,
                    folders: None,
                    loading: is_dir,
                    multiple: false,
                    error: None,
                    free_space,
                    total_space,
                    is_drive,
                    cancel: cancel.clone(),
                });
                if is_dir {
                    let target = path.clone();
                    cx.spawn(async move |this, cx| {
                        let stats = cx
                            .background_spawn(async move { props::dir_stats(&target, &cancel) })
                            .await;
                        this.update(cx, |app, cx| {
                            if let Some(state) = app.properties.as_mut()
                                && state.path == path
                                && !stats.cancelled
                            {
                                state.loading = false;
                                state.size = Some(stats.size);
                                state.items = Some(stats.files + stats.folders);
                                state.files = Some(stats.files);
                                state.folders = Some(stats.folders);
                            }
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }
            }
            Err(error) => {
                self.status = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn open_properties_for_selection(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        match paths.len() {
            0 => {
                let current = self.tab().path.clone();
                self.open_properties(current, cx);
            }
            1 => self.open_properties(paths[0].clone(), cx),
            _ => {
                let mut total = 0u64;
                let mut modified: Option<SystemTime> = None;
                let first_location = paths[0]
                    .parent()
                    .map(|parent| parent.display().to_string())
                    .unwrap_or_default();
                let mut same_location = true;
                for path in &paths {
                    if let Ok(meta) = std::fs::metadata(path) {
                        if meta.is_file() {
                            total = total.saturating_add(meta.len());
                        }
                        if let Ok(time) = meta.modified() {
                            modified = Some(match modified {
                                Some(previous) => previous.max(time),
                                None => time,
                            });
                        }
                    }
                    let location = path
                        .parent()
                        .map(|parent| parent.display().to_string())
                        .unwrap_or_default();
                    if location != first_location {
                        same_location = false;
                    }
                }
                let location = if same_location {
                    first_location
                } else {
                    "Varias ubicaciones".to_string()
                };
                self.finish_rename(cx);
                self.menus.clear();
                self.properties = Some(PropertiesState {
                    path: PathBuf::new(),
                    name: format!("{} elementos seleccionados", paths.len()),
                    kind: "Varios tipos".to_string(),
                    location,
                    size: Some(total),
                    modified,
                    created: None,
                    accessed: None,
                    mode: 0,
                    edit_mode: 0,
                    icon: "file_unknown",
                    owner: String::new(),
                    owner_id: 0,
                    group: String::new(),
                    group_id: 0,
                    is_dir: false,
                    is_symlink: false,
                    link_target: None,
                    link_status: None,
                    items: Some(paths.len() as u64),
                    files: None,
                    folders: None,
                    loading: false,
                    multiple: true,
                    error: None,
                    free_space: None,
                    total_space: None,
                    is_drive: false,
                    cancel: Arc::new(AtomicBool::new(false)),
                });
                cx.notify();
            }
        }
    }

    pub(crate) fn toggle_properties_bit(&mut self, bit: u32, cx: &mut Context<Self>) {
        if let Some(state) = self.properties.as_mut() {
            if state.multiple || state.is_symlink {
                return;
            }
            state.edit_mode ^= bit & 0o0777;
            state.error = None;
        }
        cx.notify();
    }

    pub(crate) fn set_properties_executable(&mut self, executable: bool, cx: &mut Context<Self>) {
        if let Some(state) = self.properties.as_mut() {
            if state.multiple || state.is_symlink {
                return;
            }
            if executable {
                state.edit_mode |= 0o111;
            } else {
                state.edit_mode &= !0o111;
            }
            state.error = None;
        }
        cx.notify();
    }

    pub(crate) fn copy_properties_path(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.properties.as_ref() else {
            return;
        };
        if state.path.as_os_str().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(state.path.display().to_string()));
        self.status = Some("Ruta copiada al portapapeles".into());
        cx.notify();
    }

    pub(crate) fn apply_properties(&mut self, close: bool, cx: &mut Context<Self>) {
        let Some(state) = self.properties.as_ref() else {
            return;
        };
        if state.multiple || state.is_symlink {
            if close {
                self.properties = None;
            }
            cx.notify();
            return;
        }
        let path = state.path.clone();
        let current_mode = state.mode;
        let edit_mode = state.edit_mode;
        if edit_mode != current_mode {
            match props::set_mode(&path, edit_mode) {
                Ok(()) => {
                    let refreshed = props::collect(&path);
                    if let Some(state) = self.properties.as_mut() {
                        match refreshed {
                            Ok(info) => {
                                state.mode = info.mode;
                                state.edit_mode = info.mode;
                                state.owner = info.owner;
                                state.owner_id = info.owner_id;
                                state.group = info.group;
                                state.group_id = info.group_id;
                                state.modified = info.modified;
                                state.created = info.created;
                                state.accessed = info.accessed;
                                if !state.is_dir {
                                    state.size = info.size;
                                }
                                state.error = None;
                            }
                            Err(error) => {
                                state.mode = edit_mode;
                                state.edit_mode = edit_mode;
                                state.error = Some(error);
                            }
                        }
                    }
                    self.status = Some("Permisos actualizados".into());
                    let active = self.active;
                    self.load_tab_force(active, cx);
                    if close
                        && self
                            .properties
                            .as_ref()
                            .is_some_and(|state| state.error.is_none())
                    {
                        self.properties = None;
                    }
                }
                Err(error) => {
                    if let Some(state) = self.properties.as_mut() {
                        state.error = Some(error);
                    }
                    self.status = None;
                }
            }
        } else if close {
            self.properties = None;
        }
        cx.notify();
    }

    pub(crate) fn open_with_dialog(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        self.open_with = Some(OpenWithState {
            path: path.clone(),
            apps: Vec::new(),
            loading: true,
            error: None,
        });
        cx.notify();
        let lookup = path.clone();
        cx.spawn(async move |this, cx| {
            let apps = cx
                .background_spawn(async move { openwith::apps_for(&lookup) })
                .await;
            this.update(cx, |app, cx| {
                if let Some(state) = app.open_with.as_mut()
                    && state.path == path
                {
                    state.loading = false;
                    if apps.is_empty() {
                        state.error =
                            Some("No se encontraron aplicaciones para este archivo".into());
                    } else {
                        state.apps = apps;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    #[allow(dead_code)]
    pub(crate) fn choose_open_with(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(state) = self.open_with.as_ref() else {
            return;
        };
        let path = state.path.clone();
        let Some(entry) = state.apps.iter().find(|app| app.id == app_id).cloned() else {
            return;
        };
        self.open_with = None;
        match openwith::launch(&entry, &path) {
            Ok(()) => self.status = None,
            Err(error) => self.status = Some(format!("Error: {error}")),
        }
        cx.notify();
    }

    pub(crate) fn request_delete_permanent(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.menus.clear();
        let message = if paths.len() == 1 {
            format!(
                "¿Seguro que quieres eliminar permanentemente «{}»?",
                paths[0]
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("elemento")
            )
        } else {
            format!(
                "¿Seguro que quieres eliminar permanentemente {} elementos?",
                paths.len()
            )
        };
        self.confirm = Some(ConfirmDialog {
            title: "Eliminar permanentemente".into(),
            message,
            confirm_label: "Eliminar".into(),
            action: ConfirmAction::DeletePermanent(paths),
        });
        cx.notify();
    }

    pub(crate) fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm = None;
        cx.notify();
    }

    pub(crate) fn confirm_action(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.confirm.take() else {
            return;
        };
        match dialog.action {
            ConfirmAction::EmptyTrash => self.execute_empty_trash(cx),
            ConfirmAction::DeletePermanent(paths) => self.execute_delete_permanent(paths, cx),
        }
    }

    fn execute_delete_permanent(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        self.status = Some("Eliminando…".into());
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let trash_files = places::trash_dir();
                    let mut errors = Vec::new();
                    for path in &paths {
                        let outcome = if path.starts_with(&trash_files) {
                            ops::remove_from_trash(path)
                        } else {
                            ops::remove_path(path)
                        };
                        if let Err(error) = outcome {
                            errors.push(error);
                        }
                    }
                    if errors.is_empty() {
                        Ok(())
                    } else {
                        Err(errors.join("; "))
                    }
                })
                .await;
            this.update(cx, |app, cx| {
                app.status = result_status(result);
                let active = app.active;
                app.load_tab_force(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn select_none(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_type_ahead();
        self.marquee.borrow_mut().take();
        let tab = self.tab_mut();
        tab.selected.clear();
        tab.anchor = None;
        tab.focus = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn invert_selection(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_type_ahead();
        self.marquee.borrow_mut().take();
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
        tab.focus = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn open_select_pattern(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.pattern_dialog = Some(PatternDialog::default());
        cx.notify();
    }

    pub(crate) fn close_pattern_dialog(&mut self, cx: &mut Context<Self>) {
        self.pattern_dialog = None;
        cx.notify();
    }

    pub(crate) fn toggle_pattern_case(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.pattern_dialog.as_mut() {
            dialog.case_sensitive = !dialog.case_sensitive;
            cx.notify();
        }
    }

    pub(crate) fn toggle_pattern_add(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.pattern_dialog.as_mut() {
            dialog.add_to_selection = !dialog.add_to_selection;
            cx.notify();
        }
    }

    pub(crate) fn pattern_match_count(&self) -> usize {
        let Some(dialog) = self.pattern_dialog.as_ref() else {
            return 0;
        };
        let pattern = dialog.query.trim();
        if pattern.is_empty() {
            return 0;
        }
        let tab = self.tab();
        tab.visible
            .iter()
            .filter(|&&ix| {
                tab.entries.get(ix).is_some_and(|entry| {
                    select_pattern::matches_pattern(&entry.name, pattern, dialog.case_sensitive)
                })
            })
            .count()
    }

    fn edit_pattern_text(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut String, &mut usize, &mut Option<(usize, usize)>),
    ) {
        let Some(dialog) = self.pattern_dialog.as_mut() else {
            return;
        };
        let mut cursor = dialog.cursor.min(dialog.query.len());
        while cursor > 0 && !dialog.query.is_char_boundary(cursor) {
            cursor -= 1;
        }
        let mut selection = dialog.selection.and_then(|(start, end)| {
            let start = start.min(dialog.query.len());
            let end = end.min(dialog.query.len());
            (start < end).then_some((start, end))
        });
        edit(&mut dialog.query, &mut cursor, &mut selection);
        dialog.cursor = cursor;
        dialog.selection = selection;
        cx.notify();
    }

    fn handle_pattern_dialog_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        if mods.control {
            match key {
                "a" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    *selection = (!text.is_empty()).then_some((0, text.len()));
                    *cursor = text.len();
                }),
                "c" | "x" => {
                    let selected = self.pattern_dialog.as_ref().and_then(|dialog| {
                        text_selected_range(&dialog.query, dialog.selection)
                            .map(|(start, end)| dialog.query[start..end].to_string())
                            .or_else(|| (!dialog.query.is_empty()).then(|| dialog.query.clone()))
                    });
                    if let Some(text) = selected {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x" {
                            self.edit_pattern_text(cx, |query, cursor, selection| {
                                text_delete_selection(query, cursor, selection);
                            });
                        }
                    }
                    cx.notify();
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.replace(['\n', '\r'], " ");
                        self.edit_pattern_text(cx, |query, cursor, selection| {
                            text_insert(query, cursor, selection, &text);
                        });
                    } else {
                        cx.notify();
                    }
                }
                "left" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, true, mods.shift);
                }),
                "right" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, false, mods.shift);
                }),
                "home" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    text_move_home(text, cursor, selection, mods.shift);
                }),
                "end" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    text_move_end(text, cursor, selection, mods.shift);
                }),
                "backspace" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    text_delete_word_back(text, cursor, selection);
                }),
                "delete" => self.edit_pattern_text(cx, |text, cursor, selection| {
                    text_delete_word_forward(text, cursor, selection);
                }),
                _ => {
                    cx.notify();
                }
            }
            return;
        }
        match key {
            "escape" => self.close_pattern_dialog(cx),
            "enter" => self.apply_pattern_dialog(cx),
            "left" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_move_left(text, cursor, selection, mods.shift);
            }),
            "right" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_move_right(text, cursor, selection, mods.shift);
            }),
            "home" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_move_home(text, cursor, selection, mods.shift);
            }),
            "end" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_move_end(text, cursor, selection, mods.shift);
            }),
            "backspace" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_backspace(text, cursor, selection);
            }),
            "delete" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_delete_forward(text, cursor, selection);
            }),
            "space" => self.edit_pattern_text(cx, |text, cursor, selection| {
                text_insert(text, cursor, selection, " ");
            }),
            _ => {
                if let Some(ch) = Self::text_char(ks) {
                    self.edit_pattern_text(cx, |text, cursor, selection| {
                        text_insert(text, cursor, selection, ch);
                    });
                } else {
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn apply_pattern_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.pattern_dialog.take() else {
            return;
        };
        let pattern = dialog.query.trim().to_string();
        if pattern.is_empty() {
            cx.notify();
            return;
        }
        let count =
            self.apply_pattern_selection(&pattern, dialog.case_sensitive, dialog.add_to_selection);
        self.status = Some(if count == 0 {
            format!("Ningún elemento coincide con «{pattern}»")
        } else if count == 1 {
            "1 elemento seleccionado por patrón".into()
        } else {
            format!("{count} elementos seleccionados por patrón")
        });
        cx.notify();
    }

    pub(crate) fn apply_pattern_selection(
        &mut self,
        pattern: &str,
        case_sensitive: bool,
        add: bool,
    ) -> usize {
        let tab = self.tab_mut();
        let mut matches = Vec::new();
        let mut first = None;
        for (pos, &ix) in tab.visible.iter().enumerate() {
            let Some(entry) = tab.entries.get(ix) else {
                continue;
            };
            if select_pattern::matches_pattern(&entry.name, pattern, case_sensitive) {
                if first.is_none() {
                    first = Some(pos);
                }
                matches.push(entry.path.clone());
            }
        }
        if !add {
            tab.selected.clear();
        }
        let count = matches.len();
        for path in matches {
            tab.selected.insert(path);
        }
        if let Some(pos) = first {
            tab.anchor = Some(pos);
            tab.focus = Some(pos);
            scroll_to_index(tab, pos);
        }
        count
    }

    pub(crate) fn open_bulk_rename(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.ensure_not_searching(cx);
        let paths = self.selected_paths();
        let items: Vec<bulk_rename::RenameItem> = paths
            .into_iter()
            .filter_map(|path| {
                let name = path.file_name()?.to_str()?.to_string();
                let is_dir = path.is_dir();
                Some(bulk_rename::RenameItem { path, name, is_dir })
            })
            .collect();
        if items.len() < 2 {
            self.status = Some("Selecciona al menos dos elementos para renombrar en lote".into());
            cx.notify();
            return;
        }
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.bulk_rename = Some(BulkRenameDialog::new(items));
        cx.notify();
    }

    pub(crate) fn close_bulk_rename(&mut self, cx: &mut Context<Self>) {
        self.bulk_rename = None;
        cx.notify();
    }

    fn edit_bulk_template(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut String, &mut usize, &mut Option<(usize, usize)>),
    ) {
        let Some(dialog) = self.bulk_rename.as_mut() else {
            return;
        };
        let mut cursor = dialog.cursor.min(dialog.template.len());
        while cursor > 0 && !dialog.template.is_char_boundary(cursor) {
            cursor -= 1;
        }
        let mut selection = dialog.selection.and_then(|(start, end)| {
            let start = start.min(dialog.template.len());
            let end = end.min(dialog.template.len());
            (start < end).then_some((start, end))
        });
        edit(&mut dialog.template, &mut cursor, &mut selection);
        dialog.cursor = cursor;
        dialog.selection = selection;
        dialog.refresh();
        cx.notify();
    }

    fn handle_bulk_rename_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        if mods.control {
            match key {
                "a" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    *selection = (!text.is_empty()).then_some((0, text.len()));
                    *cursor = text.len();
                }),
                "c" | "x" => {
                    let selected = self.bulk_rename.as_ref().and_then(|dialog| {
                        text_selected_range(&dialog.template, dialog.selection)
                            .map(|(start, end)| dialog.template[start..end].to_string())
                            .or_else(|| {
                                (!dialog.template.is_empty()).then(|| dialog.template.clone())
                            })
                    });
                    if let Some(text) = selected {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x" {
                            self.edit_bulk_template(cx, |query, cursor, selection| {
                                text_delete_selection(query, cursor, selection);
                            });
                        }
                    }
                    cx.notify();
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.replace(['\n', '\r'], " ");
                        self.edit_bulk_template(cx, |query, cursor, selection| {
                            text_insert(query, cursor, selection, &text);
                        });
                    } else {
                        cx.notify();
                    }
                }
                "left" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, true, mods.shift);
                }),
                "right" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, false, mods.shift);
                }),
                "home" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    text_move_home(text, cursor, selection, mods.shift);
                }),
                "end" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    text_move_end(text, cursor, selection, mods.shift);
                }),
                "backspace" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    text_delete_word_back(text, cursor, selection);
                }),
                "delete" => self.edit_bulk_template(cx, |text, cursor, selection| {
                    text_delete_word_forward(text, cursor, selection);
                }),
                _ => {
                    cx.notify();
                }
            }
            return;
        }
        match key {
            "escape" => self.close_bulk_rename(cx),
            "enter" => self.apply_bulk_rename(cx),
            "left" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_move_left(text, cursor, selection, mods.shift);
            }),
            "right" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_move_right(text, cursor, selection, mods.shift);
            }),
            "home" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_move_home(text, cursor, selection, mods.shift);
            }),
            "end" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_move_end(text, cursor, selection, mods.shift);
            }),
            "backspace" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_backspace(text, cursor, selection);
            }),
            "delete" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_delete_forward(text, cursor, selection);
            }),
            "space" => self.edit_bulk_template(cx, |text, cursor, selection| {
                text_insert(text, cursor, selection, " ");
            }),
            _ => {
                if let Some(ch) = Self::text_char(ks) {
                    self.edit_bulk_template(cx, |text, cursor, selection| {
                        text_insert(text, cursor, selection, ch);
                    });
                } else {
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn apply_bulk_rename(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self
            .bulk_rename
            .as_ref()
            .map(|dialog| dialog.preview.clone())
        else {
            return;
        };
        if !preview.can_apply {
            let message = if let Some(error) = preview.template_error.as_ref() {
                error.clone()
            } else if preview.rows.iter().any(|row| row.error.is_some()) {
                "Corrige los errores antes de renombrar".into()
            } else {
                "No hay cambios que aplicar".into()
            };
            if let Some(dialog) = self.bulk_rename.as_mut() {
                dialog.error = Some(message);
            }
            cx.notify();
            return;
        }
        match bulk_rename::apply_renames(&preview.rows) {
            Ok(pairs) => {
                self.bulk_rename = None;
                if !pairs.is_empty() {
                    let count = pairs.len();
                    self.push_undo(UndoAction::BulkRename {
                        pairs: pairs.clone(),
                    });
                    let pending: HashSet<PathBuf> =
                        pairs.iter().map(|(_, new)| new.clone()).collect();
                    self.tab_mut().pending_select = Some(pending);
                    self.status = Some(if count == 1 {
                        "1 elemento renombrado".into()
                    } else {
                        format!("{count} elementos renombrados")
                    });
                    self.reload_active(cx);
                }
                cx.notify();
            }
            Err(error) => {
                if let Some(dialog) = self.bulk_rename.as_mut() {
                    dialog.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn toggle_extensions(&mut self, cx: &mut Context<Self>) {
        let value = !self.settings.show_extensions;
        self.set_show_extensions(value, cx);
    }

    pub(crate) fn request_empty_trash(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        if !trash_has_items() {
            self.status = Some("La Papelera de reciclaje ya está vacía".into());
            cx.notify();
            return;
        }
        self.confirm = Some(ConfirmDialog {
            title: "Vaciar la Papelera de reciclaje".into(),
            message: "¿Seguro que quieres eliminar permanentemente todos los elementos de la Papelera de reciclaje?".into(),
            confirm_label: "Vaciar".into(),
            action: ConfirmAction::EmptyTrash,
        });
        cx.notify();
    }

    fn execute_empty_trash(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.status = Some("Vaciando la Papelera de reciclaje…".into());
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { ops::empty_trash() }).await;
            this.update(cx, |app, cx| {
                app.status = result_status(result);
                let active = app.active;
                app.load_tab_force(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn copy_selection(&mut self, cut: bool, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.clipboard = Some(Clipboard { paths, cut });
        self.status = None;
        cx.notify();
    }

    pub(crate) fn copy_path(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.tab().path.clone());
        }
        let text = paths
            .iter()
            .map(|path| {
                if path.starts_with(places::trash_dir()) {
                    ops::trash_original_path(path)
                        .map(|original| original.display().to_string())
                        .unwrap_or_else(|| path.display().to_string())
                } else {
                    path.display().to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.status = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn drag_paths(&self, pressed: &Path) -> Vec<PathBuf> {
        let tab = self.tab();
        if tab.selected.contains(pressed) {
            let selected = self.selected_paths();
            if !selected.is_empty() {
                return selected;
            }
        }
        vec![pressed.to_path_buf()]
    }

    pub(crate) fn drag_preview_info(&self, pressed: &Path) -> DragPreviewInfo {
        let paths = self.drag_paths(pressed);
        let count = paths.len();
        let tab = self.tab();
        if count <= 1 {
            if let Some(entry) = tab.entries.iter().find(|entry| entry.path == pressed) {
                return DragPreviewInfo {
                    name: Some(entry.name.clone()),
                    count: 1,
                    icon: fs::file_icon(entry),
                    is_dir: entry.is_dir(),
                };
            }
            let is_dir = pressed.is_dir();
            let ext = pressed
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_lowercase();
            return DragPreviewInfo {
                name: pressed
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_string),
                count: 1,
                icon: fs::file_icon_name(is_dir, false, &ext),
                is_dir,
            };
        }
        DragPreviewInfo {
            name: None,
            count,
            icon: "folder",
            is_dir: true,
        }
    }

    pub(crate) fn drop_drag(
        &mut self,
        drag: &FileDrag,
        target: DropTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        self.pending_click = None;
        let mods = window.modifiers();
        let copy = mods.control && !mods.shift;
        let paths = self.drag_paths(&drag.pressed);
        let normalized: Vec<PathBuf> = paths.iter().map(|path| normalize_path(path)).collect();
        let allowed = match &target {
            DropTarget::Folder(dest) => {
                drop_target_allows(&normalized, &DropTarget::Folder(normalize_path(dest)), copy)
            }
            DropTarget::Trash => drop_target_allows(&normalized, &target, copy),
        };
        if !allowed {
            return;
        }
        match target {
            DropTarget::Trash => self.trash_paths(paths, cx),
            DropTarget::Folder(dest) => self.start_transfer(paths, dest, !copy, cx),
        }
    }

    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        let own_text = self.clipboard.as_ref().map(|clip| {
            clip.paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("\n")
        });
        let system_text = cx.read_from_clipboard().and_then(|item| item.text());
        let external_replaced = match (&own_text, &system_text) {
            (Some(own), Some(text)) => text.trim() != own.trim(),
            _ => false,
        };
        if (self.clipboard.is_none() || external_replaced)
            && let Some(text) = system_text
        {
            let (paths, cut) = ops::parse_clipboard_paths(&text);
            if !paths.is_empty() {
                self.clipboard = Some(Clipboard { paths, cut });
            } else if external_replaced {
                self.clipboard = None;
            }
        }
        let Some(clip) = self.clipboard.clone() else {
            self.status = Some("No hay nada que pegar".into());
            cx.notify();
            return;
        };
        let dest = self.tab().path.clone();
        let cut = clip.cut;
        let paths = clip.paths;
        self.menus.clear();
        self.start_transfer(paths, dest, cut, cx);
    }

    fn start_transfer(
        &mut self,
        paths: Vec<PathBuf>,
        dest: PathBuf,
        cut: bool,
        cx: &mut Context<Self>,
    ) {
        let dest = normalize_path(&dest);
        let conflicts = transfer_conflicts(&paths, &dest);
        if !conflicts.is_empty() {
            let count = conflicts.len();
            self.conflict = Some(ConflictDialog {
                sources: paths,
                dest_dir: dest,
                cut,
                conflicts,
                index: 0,
                decisions: vec![None; count],
                apply_all: false,
            });
            self.status = None;
            cx.notify();
            return;
        }
        self.run_paste(paths, dest, cut, Vec::new(), cx);
    }

    pub(crate) fn toggle_conflict_apply_all(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.conflict.as_mut() {
            dialog.apply_all = !dialog.apply_all;
        }
        cx.notify();
    }

    pub(crate) fn resolve_conflict(&mut self, policy: ops::ConflictPolicy, cx: &mut Context<Self>) {
        let Some(dialog) = self.conflict.as_mut() else {
            return;
        };
        if dialog.apply_all {
            for decision in dialog.decisions.iter_mut() {
                if decision.is_none() {
                    *decision = Some(policy);
                }
            }
            dialog.index = dialog.conflicts.len();
        } else {
            if dialog.index < dialog.decisions.len() {
                dialog.decisions[dialog.index] = Some(policy);
            }
            dialog.index += 1;
        }
        if dialog.index >= dialog.conflicts.len() {
            let dialog = self.conflict.take().unwrap();
            let policies: Vec<(PathBuf, ops::ConflictPolicy)> = dialog
                .conflicts
                .iter()
                .zip(dialog.decisions.iter())
                .map(|(item, decision)| {
                    (
                        item.source.clone(),
                        decision.unwrap_or(ops::ConflictPolicy::KeepBoth),
                    )
                })
                .collect();
            self.run_paste(dialog.sources, dialog.dest_dir, dialog.cut, policies, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn cancel_conflict(&mut self, cx: &mut Context<Self>) {
        self.conflict = None;
        self.status = None;
        cx.notify();
    }

    fn run_paste(
        &mut self,
        paths: Vec<PathBuf>,
        dest: PathBuf,
        cut: bool,
        policies: Vec<(PathBuf, ops::ConflictPolicy)>,
        cx: &mut Context<Self>,
    ) {
        self.status = Some(if cut { "Moviendo…" } else { "Copiando…" }.into());
        self.menus.clear();
        cx.notify();
        let paths_bg = paths.clone();
        let dest_bg = dest.clone();
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_spawn(async move {
                    let mut combined = ops::CopyReport::default();
                    for src in &paths_bg {
                        let policy = policies
                            .iter()
                            .find(|(path, _)| path == src)
                            .map(|(_, policy)| *policy)
                            .unwrap_or(ops::ConflictPolicy::KeepBoth);
                        let report = ops::copy_into_with_policy(
                            std::slice::from_ref(src),
                            &dest_bg,
                            cut,
                            policy,
                        );
                        combined.done += report.done;
                        combined.skipped += report.skipped;
                        combined.moved.extend(report.moved);
                        combined.errors.extend(report.errors);
                    }
                    combined
                })
                .await;
            this.update(cx, |app, cx| {
                app.finish_paste(report, cut, paths, dest, cx);
            })
            .ok();
        })
        .detach();
    }

    fn finish_paste(
        &mut self,
        report: ops::CopyReport,
        cut: bool,
        paths: Vec<PathBuf>,
        dest: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if cut && !report.moved.is_empty() {
            self.push_undo(UndoAction::Move {
                pairs: report.moved.clone(),
            });
        }
        let clipboard_matches = self
            .clipboard
            .as_ref()
            .is_some_and(|clip| clip.cut && clip.paths == paths);
        if cut && clipboard_matches {
            if report.errors.is_empty() {
                self.clipboard = None;
                cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            } else {
                let failed: Vec<PathBuf> =
                    paths.iter().filter(|path| path.exists()).cloned().collect();
                self.clipboard = if failed.is_empty() {
                    None
                } else {
                    Some(Clipboard {
                        paths: failed,
                        cut: true,
                    })
                };
            }
        }
        self.status = errors_status(&report.errors);
        self.reload_tabs_for_dest(&dest, cx);
        let active = self.active;
        self.load_tab_force(active, cx);
        cx.notify();
    }

    fn reload_tabs_for_dest(&mut self, dest: &Path, cx: &mut Context<Self>) {
        let dest = normalize_path(dest);
        let active = self.active;
        let targets: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(ix, tab)| {
                (ix != active && normalize_path(&tab.path) == dest).then_some(ix)
            })
            .collect();
        for ix in targets {
            self.load_tab_force(ix, cx);
        }
    }

    fn trash_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        self.status = Some("Eliminando…".into());
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { ops::trash(&paths) }).await;
            this.update(cx, |app, cx| {
                let (pairs, errors) = result;
                if !pairs.is_empty() {
                    app.push_undo(UndoAction::Trash { pairs });
                }
                app.status = errors_status(&errors);
                let trash = places::trash_dir();
                app.reload_tabs_for_dest(&trash, cx);
                let active = app.active;
                app.load_tab_force(active, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn delete_selection(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let in_trash = self.tab().path.starts_with(places::trash_dir());
        if in_trash {
            self.request_delete_permanent(cx);
            return;
        }
        self.trash_paths(paths, cx);
    }

    pub(crate) fn restore_selection(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.status = Some("Restaurando…".into());
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut restored = Vec::new();
                    let mut errors = Vec::new();
                    for path in &paths {
                        match ops::restore_from_trash(path) {
                            Ok(original) => restored.push(original),
                            Err(error) => errors.push(error),
                        }
                    }
                    (restored, errors)
                })
                .await;
            this.update(cx, |app, cx| {
                let (restored, errors) = result;
                let status = errors_status(&errors);
                let pending: HashSet<PathBuf> = restored.iter().cloned().collect();
                if let Some(parent) = restored
                    .first()
                    .and_then(|path| path.parent())
                    .map(Path::to_path_buf)
                {
                    if app.tab().path != parent {
                        app.navigate_to_selection(parent, pending, cx);
                        if status.is_some() {
                            app.status = status;
                        }
                    } else {
                        app.status = status;
                        if !pending.is_empty() {
                            app.tab_mut().pending_select = Some(pending);
                        }
                        let active = app.active;
                        app.load_tab_force(active, cx);
                    }
                } else {
                    app.status = status;
                    let active = app.active;
                    app.load_tab_force(active, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn share_selection(&mut self, cx: &mut Context<Self>) {
        if self.in_trash() {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        let paths: Vec<String> = self
            .selected_paths()
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        if paths.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")));
        self.status = None;
        cx.notify();
    }

    pub(crate) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.marquee.borrow_mut().take();
        self.reset_type_ahead();
        let tab = self.tab_mut();
        let selected: HashSet<PathBuf> = tab
            .visible
            .iter()
            .map(|&i| tab.entries[i].path.clone())
            .collect();
        let has_items = !selected.is_empty();
        tab.selected = selected;
        tab.anchor = if has_items { Some(0) } else { None };
        tab.focus = if has_items { Some(0) } else { None };
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn sort_by(&mut self, key: SortKey, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.marquee.borrow_mut().take();
        let tab = self.tab_mut();
        if tab.sort_key == key {
            tab.sort_asc = !tab.sort_asc;
        } else {
            tab.sort_key = key;
            tab.sort_asc = true;
        }
        let (sort_key, sort_asc, folders_first) = (tab.sort_key, tab.sort_asc, tab.folders_first);
        fs::sort_entries_with(&mut tab.entries, sort_key, sort_asc, folders_first);
        self.settings.sort_key = sort_key;
        self.settings.sort_asc = sort_asc;
        save_settings(&self.settings);
        self.reset_type_ahead();
        let active = self.active;
        self.rebuild_visible(active);
        resync_focus(self.tab_mut());
        let tab = self.tab_mut();
        if let Some(ix) = tab.focus {
            scroll_to_index(tab, ix);
        }
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn set_sort(&mut self, key: SortKey, asc: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.marquee.borrow_mut().take();
        let tab = self.tab_mut();
        tab.sort_key = key;
        tab.sort_asc = asc;
        let folders_first = tab.folders_first;
        fs::sort_entries_with(&mut tab.entries, key, asc, folders_first);
        self.settings.sort_key = key;
        self.settings.sort_asc = asc;
        save_settings(&self.settings);
        self.reset_type_ahead();
        let active = self.active;
        self.rebuild_visible(active);
        resync_focus(self.tab_mut());
        let tab = self.tab_mut();
        if let Some(ix) = tab.focus {
            scroll_to_index(tab, ix);
        }
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn toggle_folders_first(&mut self, cx: &mut Context<Self>) {
        let value = !self.settings.folders_first;
        self.set_folders_first(value, cx);
    }

    pub(crate) fn set_folders_first(&mut self, value: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.marquee.borrow_mut().take();
        self.settings.folders_first = value;
        save_settings(&self.settings);
        for tab in &mut self.tabs {
            tab.folders_first = value;
            fs::sort_entries_with(
                &mut tab.entries,
                tab.sort_key,
                tab.sort_asc,
                tab.folders_first,
            );
        }
        for ix in 0..self.tabs.len() {
            self.rebuild_visible(ix);
        }
        resync_focus(self.tab_mut());
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        self.settings.default_view = mode;
        save_settings(&self.settings);
        self.tab_mut().view_mode = mode;
        self.menus.clear();
        let tab = self.tab_mut();
        if let Some(ix) = tab.focus.or_else(|| tab.selected_visible_index()) {
            scroll_to_index(tab, ix);
        } else {
            reset_scroll(tab);
        }
        cx.notify();
    }

    pub(crate) fn set_default_view(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.set_view_mode(mode, cx);
    }

    #[allow(dead_code)]
    pub(crate) fn cycle_view_mode(&mut self, delta: isize, cx: &mut Context<Self>) {
        let current = self.tab().view_mode;
        let modes = ViewMode::ALL;
        let index = modes
            .iter()
            .position(|mode| *mode == current)
            .unwrap_or(modes.len() - 1);
        let next = (index as isize + delta).rem_euclid(modes.len() as isize) as usize;
        self.set_view_mode(modes[next], cx);
    }

    pub(crate) fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        let value = !self.settings.show_hidden;
        self.set_show_hidden(value, cx);
    }

    pub(crate) fn set_show_hidden(&mut self, value: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.marquee.borrow_mut().take();
        self.settings.show_hidden = value;
        save_settings(&self.settings);
        for tab in &mut self.tabs {
            tab.show_hidden = value;
        }
        self.menus.clear();
        let active = self.active;
        if !self.tab().filter.trim().is_empty() {
            self.start_search(active, cx);
        } else {
            for ix in 0..self.tabs.len() {
                self.rebuild_visible(ix);
            }
            resync_focus(self.tab_mut());
        }
        cx.notify();
    }

    pub(crate) fn set_show_extensions(&mut self, value: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.settings.show_extensions = value;
        save_settings(&self.settings);
        for tab in &mut self.tabs {
            tab.show_extensions = value;
        }
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn set_previews_enabled(&mut self, value: bool, cx: &mut Context<Self>) {
        self.settings.previews = value;
        save_settings(&self.settings);
        if !value {
            self.clear_thumbs(cx);
            self.clear_preview(cx);
        }
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn icon_size_for(&self, mode: ViewMode) -> f32 {
        icon_size_for_value(self.settings.icon_size, mode)
    }

    pub(crate) fn cell_size_for(&self, mode: ViewMode) -> (f32, f32) {
        cell_size_for_value(self.settings.icon_size, mode)
    }

    pub(crate) fn columns_for(&self, mode: ViewMode, viewport_width: f32) -> usize {
        columns_for_value(self.settings.icon_size, mode, viewport_width)
    }

    #[allow(dead_code)]
    pub(crate) fn set_icon_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.settings.icon_size = clamp_icon_size(size);
        save_settings(&self.settings);
        cx.notify();
    }

    pub(crate) fn zoom_action(&mut self, action: ZoomAction, cx: &mut Context<Self>) {
        let current = self.settings.icon_size;
        let next = zoom::apply_zoom(current, action);
        if (next - current).abs() > 0.01 {
            self.settings.icon_size = next;
            save_settings(&self.settings);
            self.status = Some(format!("Zoom: {}", zoom::zoom_label(next)));
        } else {
            self.status = Some(format!(
                "Zoom: {} (límite alcanzado)",
                zoom::zoom_label(current)
            ));
        }
        cx.notify();
    }

    pub(crate) fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.settings.sidebar_width = clamp_sidebar_width(width);
        save_settings(&self.settings);
        cx.notify();
    }

    pub(crate) fn toggle_sidebar_collapsed(&mut self, cx: &mut Context<Self>) {
        self.settings.sidebar_collapsed = !self.settings.sidebar_collapsed;
        save_settings(&self.settings);
        cx.notify();
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.tab_panel = None;
        self.menus.clear();
        self.settings_open = true;
        self.default_explorer_error = None;
        self.sync_default_explorer();
        cx.notify();
    }

    fn sync_default_explorer(&mut self) {
        if let Some(actual) = defaults::is_default(&defaults::SystemRunner)
            && actual != self.settings.default_explorer
        {
            self.settings.default_explorer = actual;
            save_settings(&self.settings);
        }
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        cx.notify();
    }

    pub(crate) fn toggle_default_explorer(&mut self, cx: &mut Context<Self>) {
        let value = !self.settings.default_explorer;
        self.set_default_explorer(value, cx);
    }

    pub(crate) fn set_default_explorer(&mut self, value: bool, cx: &mut Context<Self>) {
        let runner = defaults::SystemRunner;
        let env = defaults::XdgEnv::from_env();
        self.default_explorer_error = None;
        if value {
            let outcome = defaults::current_exe_path().and_then(|exe| {
                defaults::enable(&runner, &env, &exe, &self.settings.previous_explorer)
            });
            match outcome {
                Ok(previous) => {
                    self.settings.previous_explorer = previous;
                    self.settings.default_explorer = true;
                    save_settings(&self.settings);
                    crate::dbus::set_enabled(true);
                    reload_portal_when_ready();
                }
                Err(error) => {
                    self.default_explorer_error = Some(format!(
                        "No se pudo establecer como predeterminado: {error}"
                    ));
                }
            }
        } else {
            match defaults::disable(&runner, &env, &self.settings.previous_explorer) {
                Ok(()) => {
                    self.settings.previous_explorer.clear();
                    self.settings.default_explorer = false;
                    save_settings(&self.settings);
                    crate::dbus::set_enabled(false);
                    reload_portal_when_ready();
                }
                Err(error) => {
                    self.default_explorer_error =
                        Some(format!("No se pudo quitar como predeterminado: {error}"));
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn set_theme_choice(&mut self, choice: ThemeChoice, cx: &mut Context<Self>) {
        self.settings.theme = choice;
        self.palette = palette_for(choice);
        save_settings(&self.settings);
        cx.notify();
    }

    fn apply_settings_to_tab(&self, tab: &mut Tab) {
        tab.show_hidden = self.settings.show_hidden;
        tab.show_extensions = self.settings.show_extensions;
        tab.folders_first = self.settings.folders_first;
        tab.sort_key = self.settings.sort_key;
        tab.sort_asc = self.settings.sort_asc;
        tab.view_mode = self.settings.default_view;
        tab.search_scope = self.settings.search_scope;
    }

    fn clear_thumbs(&mut self, cx: &mut Context<Self>) {
        self.thumb_queue.clear();
        self.thumb_order.clear();
        self.thumb_last_notify = None;
        self.thumb_dirty = false;
        let thumbs = std::mem::take(&mut self.thumbs);
        let mut freed = false;
        for (_, state) in thumbs {
            if let ThumbState::Ready(image) = state {
                cx.drop_image(image, None);
                freed = true;
            }
        }
        if freed {
            let executor = cx.background_executor().clone();
            let timer_executor = executor.clone();
            executor
                .spawn(async move {
                    timer_executor.timer(Duration::from_millis(50)).await;
                    unsafe {
                        libc::malloc_trim(0);
                    }
                })
                .detach();
        }
    }

    fn clear_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_request += 1;
        self.preview_pending = None;
        self.preview_failed = None;
        if let Some(cancel) = self.preview_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some((_, image)) = self.preview_image.take() {
            cx.drop_image(image, None);
        }
    }

    fn cancel_pending_thumbs(&mut self) {
        self.thumb_queue.clear();
        let loading: HashSet<PathBuf> = self
            .thumbs
            .iter()
            .filter_map(|(path, state)| match state {
                ThumbState::Loading => Some(path.clone()),
                _ => None,
            })
            .collect();
        if loading.is_empty() {
            return;
        }
        for path in &loading {
            self.thumbs.remove(path);
        }
        self.thumb_order.retain(|path| !loading.contains(path));
    }

    fn remove_thumb(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.thumbs.remove(path) {
            Some(ThumbState::Ready(image)) => cx.drop_image(image, None),
            Some(ThumbState::Loading) => {
                self.thumb_queue.retain(|queued| queued.as_path() != path);
            }
            Some(ThumbState::Failed) | None => {}
        }
    }

    fn sync_thumbs_dir(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.thumbs_dir.as_deref() == Some(path) {
            return;
        }
        self.thumbs_dir = Some(path.to_path_buf());
        self.cancel_pending_thumbs();
        self.clear_preview(cx);
    }

    pub(crate) fn request_thumbs(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if !self.settings.previews {
            return;
        }
        let visible: HashSet<PathBuf> = paths.iter().cloned().collect();
        let mut queued = false;
        let mut prefilled = false;
        for path in paths {
            if !thumbs::is_previewable(path) {
                continue;
            }
            if !self.thumbs.contains_key(path) {
                if let Some(rgba) = thumbs::load_cached_thumb(path, thumbs::THUMB_SIZE) {
                    let image = Arc::new(RenderImage::new([image::Frame::new(to_bgra(rgba))]));
                    self.thumbs.insert(path.clone(), ThumbState::Ready(image));
                    prefilled = true;
                } else {
                    self.thumbs.insert(path.clone(), ThumbState::Loading);
                    self.thumb_queue.push_back(path.clone());
                    queued = true;
                }
            }
            let _ = lru_insert(&mut self.thumb_order, path, usize::MAX);
        }
        for evicted in thumb_cache_evictions(&mut self.thumb_order, &visible, THUMB_CACHE_LIMIT) {
            self.remove_thumb(&evicted, cx);
        }
        if queued && !self.thumb_worker_running {
            self.thumb_worker_running = true;
            cx.spawn(async move |this, cx| {
                loop {
                    let job = this.update(cx, |app, _| {
                        let job = app.thumb_queue.pop_front();
                        if job.is_none() {
                            app.thumb_worker_running = false;
                        }
                        job
                    });
                    let Ok(job) = job else {
                        break;
                    };
                    let Some(path) = job else {
                        break;
                    };
                    let load_path = path.clone();
                    let result = cx
                        .background_spawn(async move {
                            thumbs::load_thumb(&load_path, thumbs::THUMB_SIZE).map(to_bgra)
                        })
                        .await;
                    let updated = this.update(cx, |app, cx| {
                        if app.settings.previews
                            && matches!(app.thumbs.get(&path), Some(ThumbState::Loading))
                        {
                            let state = match result {
                                Some(rgba) => ThumbState::Ready(Arc::new(RenderImage::new([
                                    image::Frame::new(rgba),
                                ]))),
                                None => ThumbState::Failed,
                            };
                            app.thumbs.insert(path, state);
                            app.thumb_dirty = true;
                        }
                        let flush = app.thumb_dirty
                            && (app.thumb_queue.is_empty()
                                || match app.thumb_last_notify {
                                    Some(last) => last.elapsed() >= THUMB_NOTIFY_INTERVAL,
                                    None => true,
                                });
                        if flush {
                            app.thumb_dirty = false;
                            app.thumb_last_notify = Some(Instant::now());
                            cx.notify();
                        }
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        if prefilled {
            cx.notify();
        }
    }

    pub(crate) fn request_preview(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        let Some(path) = path.filter(|path| self.settings.previews && thumbs::is_previewable(path))
        else {
            let had_preview = self.preview_image.is_some();
            self.clear_preview(cx);
            if had_preview {
                cx.notify();
            }
            return;
        };
        if self
            .preview_image
            .as_ref()
            .is_some_and(|(current, _)| current == path)
            || self.preview_pending.as_deref() == Some(path)
            || self.preview_failed.as_deref() == Some(path)
        {
            return;
        }
        self.clear_preview(cx);
        let request = self.preview_request;
        self.preview_pending = Some(path.to_path_buf());
        let cancel = Arc::new(AtomicBool::new(false));
        self.preview_cancel = Some(cancel.clone());
        let target = path.to_path_buf();
        let load_path = target.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if cancel.load(Ordering::Relaxed) {
                        return None;
                    }
                    thumbs::load_thumb(&load_path, thumbs::PREVIEW_SIZE).map(to_bgra)
                })
                .await;
            this.update(cx, |app, cx| {
                if app.preview_request != request || !app.settings.previews {
                    return;
                }
                app.preview_pending = None;
                app.preview_cancel = None;
                if result.is_none() {
                    app.preview_failed = Some(target.clone());
                }
                app.preview_image = result.map(|rgba| {
                    (
                        target,
                        Arc::new(RenderImage::new([image::Frame::new(rgba)])),
                    )
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn copy_view_settings(&self, tab: &mut Tab) {
        let current = self.tab();
        tab.view_mode = current.view_mode;
        tab.sort_key = current.sort_key;
        tab.sort_asc = current.sort_asc;
        tab.folders_first = current.folders_first;
        tab.show_hidden = current.show_hidden;
        tab.show_extensions = current.show_extensions;
        tab.search_scope = current.search_scope;
    }

    pub(crate) fn select_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        self.finish_rename(cx);
        self.reset_type_ahead();
        self.reset_pointer_state();
        self.active = ix;
        self.status = None;
        self.tab_panel = None;
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.open_with = None;
        let path = self.tab().path.clone();
        self.sync_thumbs_dir(&path, cx);
        self.sync_watcher();
        self.refresh_if_dir_changed(ix, cx);
        cx.notify();
    }

    pub(crate) fn select_tab_number(&mut self, number: usize, cx: &mut Context<Self>) {
        if number == 0 || self.tabs.is_empty() {
            return;
        }
        let index = if number >= 9 {
            self.tabs.len() - 1
        } else {
            number - 1
        };
        if index < self.tabs.len() {
            self.select_tab(index, cx);
        }
    }

    pub(crate) fn reorder_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        self.finish_rename(cx);
        let active_id = self.tabs.get(self.active).map(|tab| tab.id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), tab);
        if let Some(active_id) = active_id
            && let Some(ix) = self.tabs.iter().position(|tab| tab.id == active_id)
        {
            self.active = ix;
        }
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn drop_tab_drag(&mut self, from: usize, cx: &mut Context<Self>) {
        let target = self.tab_drag_target.take();
        if let Some(to) = target {
            self.reorder_tab(from, to, cx);
        }
        cx.notify();
    }

    pub(crate) fn new_tab(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        self.status = None;
        let mut tab = Tab::new(places::home_dir());
        self.copy_view_settings(&mut tab);
        self.apply_settings_to_tab(&mut tab);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.tab_panel = None;
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn handle_dbus_request(
        &mut self,
        request: crate::dbus::Request,
        cx: &mut Context<Self>,
    ) {
        match request {
            crate::dbus::Request::ShowFolders(paths) => {
                for path in paths.into_iter().filter(|path| path.is_dir()) {
                    self.open_in_new_tab(path, cx);
                }
            }
            crate::dbus::Request::ShowItems(paths) => {
                for path in paths {
                    self.open_in_new_tab(path, cx);
                }
            }
            crate::dbus::Request::ShowProperties(paths) => {
                if let Some(path) = paths.into_iter().next() {
                    self.open_properties(path, cx);
                }
            }
            crate::dbus::Request::Open(paths) => {
                for path in paths {
                    self.open_path(&path, cx);
                }
            }
        }
    }

    fn finish_picker_result(
        &mut self,
        response: u32,
        uris: Vec<String>,
        close_window: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        crate::dbus::complete_picker(PickerResult {
            id: picker.request.id,
            response,
            uris,
        });
        if close_window && let Some(handle) = picker.window_handle {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        cx.notify();
    }

    pub(crate) fn cancel_picker(&mut self, cx: &mut Context<Self>) {
        self.finish_picker_result(1, Vec::new(), true, cx);
    }

    pub(crate) fn cancel_picker_on_close(&mut self, cx: &mut Context<Self>) {
        self.finish_picker_result(1, Vec::new(), false, cx);
    }

    pub(crate) fn accept_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let request = picker.request.clone();
        let filename = picker.filename.trim().to_string();
        let current_dir = self.tab().path.clone();
        let selected = self.selected_paths();
        let mut error: Option<String> = None;
        let mut uris: Vec<String> = Vec::new();
        match request.kind {
            PickerKind::OpenFile => {
                if request.directory {
                    let dirs: Vec<PathBuf> =
                        selected.into_iter().filter(|path| path.is_dir()).collect();
                    let targets = if dirs.is_empty() {
                        if current_dir.is_dir() {
                            vec![current_dir.clone()]
                        } else {
                            Vec::new()
                        }
                    } else if request.multiple {
                        dirs
                    } else {
                        dirs.into_iter().take(1).collect()
                    };
                    if targets.is_empty() {
                        error = Some("Selecciona una carpeta.".into());
                    } else {
                        uris = targets
                            .iter()
                            .map(|path| ops::path_to_file_uri(path))
                            .collect();
                    }
                } else {
                    let files: Vec<PathBuf> =
                        selected.into_iter().filter(|path| path.is_file()).collect();
                    let targets = if request.multiple {
                        files
                    } else {
                        files.into_iter().take(1).collect()
                    };
                    if targets.is_empty() {
                        error = Some("Selecciona un archivo.".into());
                    } else {
                        uris = targets
                            .iter()
                            .map(|path| ops::path_to_file_uri(path))
                            .collect();
                    }
                }
            }
            PickerKind::SaveFile => {
                if filename.is_empty() {
                    error = Some("Escribe un nombre de archivo.".into());
                } else if filename == "."
                    || filename == ".."
                    || filename.ends_with('/')
                    || filename.contains('\0')
                {
                    error = Some("Nombre de archivo no válido.".into());
                } else {
                    let target = if Path::new(&filename).is_absolute() {
                        PathBuf::from(&filename)
                    } else {
                        current_dir.join(&filename)
                    };
                    if target.is_dir() {
                        error = Some("El nombre coincide con una carpeta.".into());
                    } else if target.file_name().is_none() {
                        error = Some("Nombre de archivo no válido.".into());
                    } else if !target.parent().is_some_and(Path::is_dir) {
                        error = Some("La carpeta de destino no existe.".into());
                    } else {
                        uris.push(ops::path_to_file_uri(&target));
                    }
                }
            }
            PickerKind::SaveFiles => {
                let names: Vec<String> = if request.files.is_empty() {
                    request
                        .current_name
                        .as_ref()
                        .filter(|name| !name.trim().is_empty())
                        .cloned()
                        .into_iter()
                        .collect()
                } else {
                    request.files.clone()
                };
                if names.is_empty() {
                    error = Some("No hay nombres de archivo para guardar.".into());
                } else {
                    let mut invalid = false;
                    let mut targets = Vec::new();
                    for raw in names {
                        let name = raw.trim();
                        if name.is_empty()
                            || name == "."
                            || name == ".."
                            || name.contains('/')
                            || name.contains('\0')
                        {
                            invalid = true;
                            break;
                        }
                        let final_name = if current_dir.join(name).exists() {
                            ops::unique_file_name(&current_dir, name, false)
                        } else {
                            name.to_string()
                        };
                        targets.push(current_dir.join(final_name));
                    }
                    if invalid {
                        error = Some("Nombre de archivo no válido.".into());
                    } else {
                        uris = targets
                            .iter()
                            .map(|path| ops::path_to_file_uri(path))
                            .collect();
                    }
                }
            }
        }
        if let Some(message) = error {
            if let Some(picker) = self.picker.as_mut() {
                picker.error = Some(message);
            }
            cx.notify();
            return;
        }
        self.finish_picker_result(0, uris, true, cx);
    }

    fn open_picker_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some((kind, directory)) = self
            .picker
            .as_ref()
            .map(|picker| (picker.request.kind, picker.request.directory))
        else {
            return;
        };
        if path.is_dir() {
            self.navigate_to(path.to_path_buf(), cx);
            return;
        }
        match kind {
            PickerKind::OpenFile => {
                if directory {
                    if let Some(picker) = self.picker.as_mut() {
                        picker.error = Some("Selecciona una carpeta.".into());
                    }
                    cx.notify();
                } else {
                    self.finish_picker_result(0, vec![ops::path_to_file_uri(path)], true, cx);
                }
            }
            PickerKind::SaveFile => {
                if let Some(picker) = self.picker.as_mut() {
                    picker.filename = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("")
                        .to_string();
                    picker.filename_cursor = picker.filename.len();
                    picker.filename_selection = None;
                    picker.error = None;
                }
                cx.notify();
            }
            PickerKind::SaveFiles => {}
        }
    }

    fn edit_picker_filename(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut String, &mut usize, &mut Option<(usize, usize)>),
    ) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        edit(
            &mut picker.filename,
            &mut picker.filename_cursor,
            &mut picker.filename_selection,
        );
        picker.filename_cursor = picker.filename_cursor.min(picker.filename.len());
        while !picker.filename.is_char_boundary(picker.filename_cursor) {
            picker.filename_cursor -= 1;
        }
        picker.error = None;
        cx.notify();
    }

    fn handle_picker_filename_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self
            .picker
            .as_ref()
            .is_none_or(|picker| picker.request.kind != PickerKind::SaveFile)
        {
            return false;
        }
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        if mods.control {
            match key {
                "a" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    *selection = if field.is_empty() {
                        None
                    } else {
                        Some((0, field.len()))
                    };
                    *cursor = field.len();
                }),
                "c" | "x" => {
                    let selected = self.picker.as_ref().and_then(|picker| {
                        text_selected_range(&picker.filename, picker.filename_selection)
                            .map(|(start, end)| picker.filename[start..end].to_string())
                            .or_else(|| Some(picker.filename.clone()))
                    });
                    if let Some(text) = selected {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x" {
                            self.edit_picker_filename(cx, |field, cursor, selection| {
                                text_delete_selection(field, cursor, selection);
                            });
                        }
                    }
                }
                "v" => {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let pasted = pasted.replace(['\n', '\r'], " ");
                        self.edit_picker_filename(cx, |field, cursor, selection| {
                            text_insert(field, cursor, selection, &pasted);
                        });
                    }
                }
                "backspace" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_delete_word_back(field, cursor, selection);
                }),
                "delete" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_delete_word_forward(field, cursor, selection);
                }),
                "left" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_word(field, cursor, selection, true, mods.shift);
                }),
                "right" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_word(field, cursor, selection, false, mods.shift);
                }),
                "home" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_home(field, cursor, selection, mods.shift);
                }),
                "end" => self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_end(field, cursor, selection, mods.shift);
                }),
                _ => return false,
            }
            return true;
        }
        if mods.alt {
            return false;
        }
        match key {
            "enter" => {
                self.accept_picker(cx);
                true
            }
            "escape" => {
                self.cancel_picker(cx);
                true
            }
            "backspace" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_backspace(field, cursor, selection);
                });
                true
            }
            "delete" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_delete_forward(field, cursor, selection);
                });
                true
            }
            "left" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_left(field, cursor, selection, mods.shift);
                });
                true
            }
            "right" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_right(field, cursor, selection, mods.shift);
                });
                true
            }
            "home" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_home(field, cursor, selection, mods.shift);
                });
                true
            }
            "end" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_move_end(field, cursor, selection, mods.shift);
                });
                true
            }
            "space" => {
                self.edit_picker_filename(cx, |field, cursor, selection| {
                    text_insert(field, cursor, selection, " ");
                });
                true
            }
            "tab" => true,
            "up" | "down" | "pageup" | "pagedown" | "f2" | "f3" | "f5" | "f9" => false,
            _ => {
                if let Some(ch) = Self::text_char(ks) {
                    self.edit_picker_filename(cx, |field, cursor, selection| {
                        text_insert(field, cursor, selection, ch);
                    });
                    true
                } else {
                    false
                }
            }
        }
    }

    pub(crate) fn picker_filename_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        if picker.request.kind != PickerKind::SaveFile {
            return;
        }
        let bounds = picker.filename_bounds.get();
        let x = f32::from(event.position.x) - f32::from(bounds.origin.x);
        let click_count = event.click_count;
        self.edit_picker_filename(cx, |field, cursor, selection| {
            let byte = crate::ui::rename_byte_at_x(field, 0, field.len(), x);
            if click_count >= 3 {
                *selection = if field.is_empty() {
                    None
                } else {
                    Some((0, field.len()))
                };
                *cursor = field.len();
            } else if click_count == 2 {
                let (start, end) = rename_word_range(field, byte);
                *selection = if start < end {
                    Some((start, end))
                } else {
                    None
                };
                *cursor = end;
            } else {
                *cursor = byte;
                *selection = None;
            }
        });
    }

    pub(crate) fn open_in_new_tab(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        self.status = None;
        let (dir, select) = if path.is_dir() {
            (path, None)
        } else {
            let parent = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(places::home_dir);
            (parent, Some(path))
        };
        let mut tab = Tab::new(dir);
        self.copy_view_settings(&mut tab);
        self.apply_settings_to_tab(&mut tab);
        if let Some(select) = select {
            let mut pending = HashSet::new();
            pending.insert(select);
            tab.pending_select = Some(pending);
        }
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.tab_panel = None;
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn open_in_new_window(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        let (dir, select) = if path.is_dir() {
            (path, None)
        } else {
            let parent = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(places::home_dir);
            (parent, Some(path))
        };
        let composited = compositor_running();
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        cx.open_window(window_options(bounds, composited), move |window, cx| {
            window.on_next_frame(|window, _| window.zoom_window());
            let app = cx.new(|cx| FileManagerApp::new_at(dir.clone(), select.clone(), cx));
            let handle = app.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
            app
        })
        .detach_and_log_err(cx);
        cx.notify();
    }

    pub(crate) fn duplicate_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(path) = self.tabs.get(ix).map(|tab| tab.path.clone()) else {
            return;
        };
        self.finish_rename(cx);
        self.reset_pointer_state();
        self.status = None;
        let mut tab = Tab::new(path);
        self.copy_view_settings(&mut tab);
        self.tabs.insert(ix + 1, tab);
        self.active = ix + 1;
        self.tab_panel = None;
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        let active = self.active;
        self.load_tab(active, cx);
        cx.notify();
    }

    pub(crate) fn close_other_tabs(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() || self.tabs.len() <= 1 {
            return;
        }
        self.finish_rename(cx);
        self.reset_pointer_state();
        let keep = self.tabs.remove(ix);
        for tab in self.tabs.drain(..) {
            self.closed_tabs.push(tab.path.clone());
        }
        self.tabs.push(keep);
        self.active = 0;
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.sync_watcher();
        cx.notify();
    }

    pub(crate) fn close_tabs_right(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix + 1 >= self.tabs.len() {
            return;
        }
        self.finish_rename(cx);
        self.reset_pointer_state();
        let removed: Vec<Tab> = self.tabs.drain(ix + 1..).collect();
        for tab in removed {
            self.closed_tabs.push(tab.path.clone());
        }
        if self.active > ix {
            self.active = ix;
        }
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.sync_watcher();
        cx.notify();
    }

    pub(crate) fn reopen_closed_tab(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.closed_tabs.pop() else {
            self.status = Some("No hay pestañas cerradas".into());
            cx.notify();
            return;
        };
        self.open_in_new_tab(path, cx);
    }

    pub(crate) fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_pointer_state();
        if self.picker.is_some() {
            self.finish_picker_result(1, Vec::new(), false, cx);
            window.remove_window();
            return;
        }
        if self.tabs.len() <= 1 {
            window.remove_window();
            return;
        }
        if ix >= self.tabs.len() {
            return;
        }
        let removed = self.tabs.remove(ix);
        self.closed_tabs.push(removed.path.clone());
        if self.closed_tabs.len() > 10 {
            self.closed_tabs.remove(0);
        }
        self.status = None;
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if self.active > ix {
            self.active -= 1;
        }
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        self.search_cursor = self.tab().filter.len();
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.open_with = None;
        let path = self.tab().path.clone();
        self.sync_thumbs_dir(&path, cx);
        let active = self.active;
        self.refresh_if_dir_changed(active, cx);
        self.sync_watcher();
        cx.notify();
    }

    pub(crate) fn next_tab(&mut self, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.finish_rename(cx);
            self.reset_type_ahead();
            self.reset_pointer_state();
            self.active = (self.active + 1) % self.tabs.len();
            self.tab_panel = None;
            self.menus.clear();
            self.search_active = false;
            self.search_selection = None;
            self.search_cursor = self.tab().filter.len();
            self.path_edit = None;
            self.path_edit_fresh = false;
            let path = self.tab().path.clone();
            self.sync_thumbs_dir(&path, cx);
            self.sync_watcher();
            let active = self.active;
            self.refresh_if_dir_changed(active, cx);
            cx.notify();
        }
    }

    pub(crate) fn prev_tab(&mut self, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.finish_rename(cx);
            self.reset_type_ahead();
            self.reset_pointer_state();
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
            self.tab_panel = None;
            self.menus.clear();
            self.search_active = false;
            self.search_selection = None;
            self.search_cursor = self.tab().filter.len();
            self.path_edit = None;
            self.path_edit_fresh = false;
            let path = self.tab().path.clone();
            self.sync_thumbs_dir(&path, cx);
            self.sync_watcher();
            let active = self.active;
            self.refresh_if_dir_changed(active, cx);
            cx.notify();
        }
    }

    pub(crate) fn pin_to_home(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.in_trash() || path.starts_with(places::trash_dir()) {
            self.trash_blocked(cx);
            return;
        }
        self.favorites.retain(|item| item != &path);
        if !self.pinned.contains(&path) {
            self.pinned.push(path);
            save_saved_lists(&self.pinned, &self.favorites);
            self.rebuild_places_fast();
        }
        self.status = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn unpin_from_home(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pinned.retain(|item| item != &path);
        save_saved_lists(&self.pinned, &self.favorites);
        self.rebuild_places_fast();
        self.status = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn add_favorite(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.in_trash() || path.starts_with(places::trash_dir()) {
            self.trash_blocked(cx);
            return;
        }
        self.pinned.retain(|item| item != &path);
        if !self.favorites.contains(&path) {
            self.favorites.push(path);
            save_saved_lists(&self.pinned, &self.favorites);
            self.rebuild_places_fast();
        }
        self.status = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn remove_favorite(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.favorites.retain(|item| item != &path);
        save_saved_lists(&self.pinned, &self.favorites);
        self.rebuild_places_fast();
        self.status = None;
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn toggle_details_pane(&mut self, cx: &mut Context<Self>) {
        self.details_pane = !self.details_pane;
        self.settings.details_pane = self.details_pane;
        save_settings(&self.settings);
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn toggle_preview_pane(&mut self, cx: &mut Context<Self>) {
        self.preview_pane = !self.preview_pane;
        self.settings.preview_pane = self.preview_pane;
        save_settings(&self.settings);
        if !self.preview_pane {
            self.clear_preview(cx);
        }
        self.menus.clear();
        cx.notify();
    }

    fn push_root_menu(
        &mut self,
        pos: Point<Pixels>,
        items: Vec<MenuItem>,
        anchor: Option<MenuAnchor>,
    ) {
        self.menus.clear();
        self.menus.push(Menu {
            pos,
            items,
            anchor,
            side: false,
            highlight: None,
            parent_ix: None,
        });
    }

    pub(crate) fn open_submenu(&mut self, ix: usize, anchor: MenuAnchor, cx: &mut Context<Self>) {
        if submenu_push(&mut self.menus, ix, anchor) {
            cx.notify();
        }
    }

    pub(crate) fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn menu_hover(
        &mut self,
        ix: usize,
        anchor: Option<MenuAnchor>,
        cx: &mut Context<Self>,
    ) {
        if hover_menu(&mut self.menus, ix, anchor) {
            cx.notify();
        }
    }

    pub(crate) fn menu_unhover(&mut self, ix: usize, cx: &mut Context<Self>) {
        if unhover_menu(&mut self.menus, ix) {
            cx.notify();
        }
    }

    pub(crate) fn menu_pointer_left(&mut self, cx: &mut Context<Self>) {
        if clear_menu_pointer_state(&mut self.menus) {
            cx.notify();
        }
    }

    pub(crate) fn open_history_menu(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let tab = self.tab();
        let history = tab.history.clone();
        let pos = tab.history_pos;
        let mut items = Vec::new();
        for (ix, entry) in history.iter().enumerate().rev() {
            let path = &entry.path;
            let label = if *path == places::home_dir() {
                "Inicio".to_string()
            } else if *path == Path::new("/") {
                "Este equipo".to_string()
            } else {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| path.display().to_string())
            };
            items.push(menu_item(
                &label,
                Some(if *path == places::home_dir() {
                    "home"
                } else {
                    "folder"
                }),
                None,
                MenuAction::OpenHistory(ix),
                path.is_dir(),
                ix == pos,
                false,
            ));
        }
        let bounds = self.address_bounds.get();
        let anchor = self.address_anchor.unwrap_or_else(|| {
            if f32::from(bounds.size.width) > 0.0 {
                MenuAnchor::from_bounds(bounds, false)
            } else {
                MenuAnchor::from_point(point(px(320.), px(120.)))
            }
        });
        self.push_root_menu(anchor_fallback(anchor), items, Some(anchor));
        cx.notify();
    }

    pub(crate) fn open_crumb_menu(
        &mut self,
        anchor: MenuAnchor,
        hidden: Vec<(String, PathBuf)>,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let items: Vec<MenuItem> = hidden
            .into_iter()
            .map(|(label, path)| {
                menu_item(
                    &label,
                    Some("folder"),
                    None,
                    MenuAction::Open(path),
                    true,
                    false,
                    false,
                )
            })
            .collect();
        self.push_root_menu(anchor_fallback(anchor), items, Some(anchor));
        cx.notify();
    }

    fn reset_type_ahead(&mut self) {
        self.type_ahead.clear();
        self.type_ahead_at = None;
        self.type_ahead_serial = self.type_ahead_serial.wrapping_add(1);
    }

    fn schedule_type_ahead_timeout(&mut self, cx: &mut Context<Self>) {
        self.type_ahead_serial = self.type_ahead_serial.wrapping_add(1);
        let serial = self.type_ahead_serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            this.update(cx, |app, cx| {
                if app.type_ahead_serial == serial && !app.type_ahead.is_empty() {
                    app.type_ahead.clear();
                    app.type_ahead_at = None;
                    app.type_ahead_serial = app.type_ahead_serial.wrapping_add(1);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn dismiss_transient_modes(&mut self, cx: &mut Context<Self>) {
        if self.rename.is_some() {
            self.finish_rename(cx);
            if self.rename.is_some() {
                self.rename = None;
            }
        }
        self.path_edit = None;
        self.path_edit_fresh = false;
        self.search_active = false;
        self.search_selection = None;
        self.tab_panel = None;
        self.menus.clear();
    }

    fn type_ahead_select(&mut self, ch: &str, cx: &mut Context<Self>) {
        let now = std::time::Instant::now();
        let expired = self
            .type_ahead_at
            .is_none_or(|at| now.duration_since(at) > Duration::from_millis(1200));
        if expired {
            self.type_ahead.clear();
        }
        self.type_ahead_at = Some(now);
        self.type_ahead.push_str(ch);
        let needle = fs::fold_text(&self.type_ahead);
        let tab = self.tab();
        let n = tab.visible.len();
        let matches = |ix: usize| -> bool {
            tab.entries
                .get(tab.visible[ix])
                .is_some_and(|entry| fs::fold_text(&entry.name).starts_with(&needle))
        };
        let focus = tab.focus;
        let found = if n == 0 {
            None
        } else if focus.is_some_and(matches) {
            focus
        } else {
            let start = focus.map(|f| f + 1).unwrap_or(0);
            (0..n)
                .map(|offset| (start + offset) % n)
                .find(|&ix| matches(ix))
        };
        if let Some(ix) = found {
            let tab = self.tab_mut();
            let path = tab.entries[tab.visible[ix]].path.clone();
            tab.selected.clear();
            tab.selected.insert(path);
            tab.anchor = Some(ix);
            tab.focus = Some(ix);
            scroll_to_index(tab, ix);
            self.menus.clear();
        }
        self.schedule_type_ahead_timeout(cx);
        cx.notify();
    }

    fn type_ahead_backspace(&mut self, cx: &mut Context<Self>) -> bool {
        if self.type_ahead.is_empty() {
            return false;
        }
        self.type_ahead.pop();
        self.type_ahead_at = Some(std::time::Instant::now());
        if self.type_ahead.is_empty() {
            self.type_ahead_serial = self.type_ahead_serial.wrapping_add(1);
            cx.notify();
            return true;
        }
        let needle = fs::fold_text(&self.type_ahead);
        let tab = self.tab();
        let n = tab.visible.len();
        let focus = tab.focus;
        let found = if n == 0 {
            None
        } else {
            (0..n)
                .map(|offset| (focus.unwrap_or(0) + offset) % n)
                .find(|&ix| {
                    tab.entries
                        .get(tab.visible[ix])
                        .is_some_and(|entry| fs::fold_text(&entry.name).starts_with(&needle))
                })
        };
        if let Some(ix) = found {
            let tab = self.tab_mut();
            let path = tab.entries[tab.visible[ix]].path.clone();
            tab.selected.clear();
            tab.selected.insert(path);
            tab.anchor = Some(ix);
            tab.focus = Some(ix);
            scroll_to_index(tab, ix);
        }
        self.schedule_type_ahead_timeout(cx);
        cx.notify();
        true
    }

    pub fn set_path_edit_cursor_at(&mut self, byte_index: usize, cx: &mut Context<Self>) {
        let Some(edit) = self.path_edit.as_mut() else {
            return;
        };
        edit.set_cursor(byte_index);
        self.path_edit_fresh = false;
        cx.notify();
    }

    #[allow(dead_code)]
    pub fn set_path_edit_cursor_from_click(
        &mut self,
        x: f32,
        char_width: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.path_edit.as_ref() else {
            return;
        };
        let width = if char_width.is_finite() && char_width > 0.0 {
            char_width
        } else {
            7.2
        };
        let chars = edit.text.chars().count();
        let char_index = if x <= 0.0 {
            0
        } else {
            ((x / width).round() as usize).min(chars)
        };
        let byte_index = edit
            .text
            .char_indices()
            .nth(char_index)
            .map(|(index, _)| index)
            .unwrap_or(edit.text.len());
        self.set_path_edit_cursor_at(byte_index, cx);
    }

    fn page_rows(&self) -> isize {
        let tab = self.tab();
        let viewport_height = f32::from(tab.list.viewport_bounds().size.height);
        let row_height = self.cell_size_for(tab.view_mode).1;
        if viewport_height <= 0.0 || row_height <= 0.0 {
            return 10;
        }
        ((viewport_height / row_height).floor() as isize).max(1)
    }

    pub(crate) fn page_scroll(&mut self, rows: isize) {
        let mode = self.tab().view_mode;
        let row_h = self.cell_size_for(mode).1;
        let tab = self.tab_mut();
        let offset = (-f32::from(tab.list.scroll_px_offset_for_scrollbar().y)).max(0.0);
        let next = (offset + rows as f32 * row_h).max(0.0);
        tab.restore_scroll.set(Some(next));
    }

    pub(crate) fn move_selection(&mut self, rows: isize, extend: bool, cx: &mut Context<Self>) {
        self.reset_type_ahead();
        let viewport_width = f32::from(self.tab().list.viewport_bounds().size.width);
        let columns = self.columns_for(self.tab().view_mode, viewport_width) as isize;
        let tab = self.tab_mut();
        let n = tab.visible.len();
        if n == 0 {
            return;
        }
        let delta = rows * columns;
        let current = tab.focus.or_else(|| tab.selected_visible_index());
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
        apply_selection_move(tab, next, extend);
        scroll_to_index(tab, next);
        cx.notify();
    }

    pub(crate) fn move_selection_horizontal(
        &mut self,
        dx: isize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        self.reset_type_ahead();
        if !self.tab().view_mode.is_icons() {
            if !extend && dx < 0 {
                self.go_up(cx);
            } else if !extend && dx > 0 {
                let selected = self.selected_paths();
                if selected.len() == 1 && selected[0].is_dir() {
                    self.navigate_to(selected[0].clone(), cx);
                }
            }
            return;
        }
        let tab = self.tab_mut();
        let n = tab.visible.len();
        if n == 0 {
            return;
        }
        let current = tab.focus.or_else(|| tab.selected_visible_index());
        let next = match current {
            Some(i) => (i as isize + dx).clamp(0, n as isize - 1) as usize,
            None => {
                if dx >= 0 {
                    0
                } else {
                    n - 1
                }
            }
        };
        apply_selection_move(tab, next, extend);
        scroll_to_index(tab, next);
        cx.notify();
    }

    pub(crate) fn select_edge(&mut self, first: bool, extend: bool, cx: &mut Context<Self>) {
        self.reset_type_ahead();
        let tab = self.tab_mut();
        let n = tab.visible.len();
        if n == 0 {
            return;
        }
        let next = if first { 0 } else { n - 1 };
        apply_selection_move(tab, next, extend);
        scroll_to_index(tab, next);
        cx.notify();
    }

    pub(crate) fn click_row(
        &mut self,
        visible_ix: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        self.reset_pointer_state();
        self.reset_type_ahead();
        self.cancel_path_edit(cx);
        self.blur_search(cx);
        let Some(&entry_ix) = self.tab().visible.get(visible_ix) else {
            return;
        };
        let path = self.tab().entries[entry_ix].path.clone();
        if let Some(rename) = self.rename.as_ref() {
            if rename.path != path {
                self.finish_rename(cx);
            } else if event.button == MouseButton::Right || event.click_count >= 2 {
                self.finish_rename(cx);
                return;
            }
        }
        if self.rename.is_none() {
            let tab = self.tab_mut();
            tab.pending_select = None;
            tab.pending_focus = None;
        }
        if event.button == MouseButton::Right {
            let tab = self.tab_mut();
            if !tab.selected.contains(&path) {
                tab.selected.clear();
                tab.selected.insert(path.clone());
                tab.anchor = Some(visible_ix);
            }
            tab.focus = Some(visible_ix);
            self.open_context_menu(event.position, Some(path), cx);
            return;
        }
        if event.button == MouseButton::Middle {
            if self.tab().entries[entry_ix].is_dir() {
                self.open_in_new_tab(path, cx);
            }
            return;
        }
        if event.click_count >= 2 {
            let tab = self.tab_mut();
            tab.selected.clear();
            tab.selected.insert(path.clone());
            tab.anchor = Some(visible_ix);
            tab.focus = Some(visible_ix);
            self.menus.clear();
            self.open_path(&path, cx);
            return;
        }
        let keep_for_drag = {
            let tab = self.tab_mut();
            if event.modifiers.shift {
                let anchor = tab.anchor.unwrap_or(visible_ix);
                let (start, end) = if anchor <= visible_ix {
                    (anchor, visible_ix)
                } else {
                    (visible_ix, anchor)
                };
                let mut selected = HashSet::new();
                for i in start..=end {
                    if let Some(&ei) = tab.visible.get(i) {
                        selected.insert(tab.entries[ei].path.clone());
                    }
                }
                tab.selected = selected;
                tab.focus = Some(visible_ix);
                false
            } else if event.modifiers.control {
                if !tab.selected.remove(&path) {
                    tab.selected.insert(path.clone());
                }
                tab.anchor = Some(visible_ix);
                tab.focus = Some(visible_ix);
                false
            } else if tab.selected.contains(&path) && tab.selected.len() > 1 {
                true
            } else {
                tab.selected.clear();
                tab.selected.insert(path.clone());
                tab.anchor = Some(visible_ix);
                tab.focus = Some(visible_ix);
                false
            }
        };
        self.pending_click = keep_for_drag.then_some(PendingClick { path, visible_ix });
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn click_empty(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.reset_type_ahead();
        self.cancel_path_edit(cx);
        self.blur_search(cx);
        self.reset_pointer_state();
        if self.rename.is_none() {
            let tab = self.tab_mut();
            tab.pending_select = None;
            tab.pending_focus = None;
        }
        if event.button == MouseButton::Right {
            if !event.modifiers.control && !event.modifiers.shift {
                let tab = self.tab_mut();
                tab.selected.clear();
                tab.anchor = None;
                tab.focus = None;
            }
            self.open_context_menu(event.position, None, cx);
            return;
        }
        if event.modifiers.control || event.modifiers.shift {
            self.menus.clear();
            cx.notify();
            return;
        }
        let tab = self.tab_mut();
        tab.selected.clear();
        tab.anchor = None;
        tab.focus = None;
        self.menus.clear();
        cx.notify();
    }

    fn reset_pointer_state(&mut self) {
        self.marquee.borrow_mut().take();
        self.pending_click = None;
    }

    pub(crate) fn clear_pending_click(&mut self) {
        self.pending_click = None;
    }

    pub(crate) fn finish_pending_click(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_click.take() else {
            return;
        };
        let tab = self.tab_mut();
        if tab.selected.len() <= 1 || !tab.selected.contains(&pending.path) {
            return;
        }
        let ix = if tab
            .visible
            .get(pending.visible_ix)
            .and_then(|&entry_ix| tab.entries.get(entry_ix))
            .is_some_and(|entry| entry.path == pending.path)
        {
            Some(pending.visible_ix)
        } else {
            tab.visible.iter().position(|&entry_ix| {
                tab.entries
                    .get(entry_ix)
                    .is_some_and(|entry| entry.path == pending.path)
            })
        };
        let Some(ix) = ix else {
            return;
        };
        tab.selected.clear();
        tab.selected.insert(pending.path);
        tab.anchor = Some(ix);
        tab.focus = Some(ix);
        self.menus.clear();
        cx.notify();
    }

    pub(crate) fn begin_marquee(&mut self, event: &MouseDownEvent) {
        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        let (left, top, offset, base_selected) = {
            let tab = self.tab();
            let vp = tab.list.viewport_bounds();
            (
                f32::from(vp.origin.x),
                f32::from(vp.origin.y),
                Self::list_scroll_offset(&tab.list),
                tab.selected.clone(),
            )
        };
        *self.marquee.borrow_mut() = Some(MarqueeState {
            start_x: x,
            start_y: y,
            cur_x: x,
            cur_y: y,
            start_cx: x - left,
            start_cy: y - top + offset,
            base_selected,
            last_hits: HashSet::new(),
            paint_rect: None,
            moved: false,
            focus_hit: None,
        });
        self.pending_click = None;
    }

    fn list_scroll_offset(list: &ListState) -> f32 {
        (-f32::from(list.scroll_px_offset_for_scrollbar().y)).max(0.0)
    }

    fn list_max_offset(list: &ListState, total_rows: usize, row_h: f32, viewport_h: f32) -> f32 {
        if f32::from(list.viewport_bounds().size.height) > 0.0 {
            f32::from(list.max_offset_for_scrollbar().y).max(0.0)
        } else {
            (total_rows as f32 * row_h - viewport_h).max(0.0)
        }
    }

    fn marquee_scroll_at(
        &self,
        y: f32,
        top: f32,
        height: f32,
        offset: f32,
        max_offset: f32,
    ) -> Option<(i8, f32)> {
        if height <= 0.0 || max_offset <= 0.0 {
            return None;
        }
        let bottom = top + height;
        let speed_for = |depth: f32| {
            (MARQUEE_MIN_SPEED
                + (depth / MARQUEE_EDGE).clamp(0.0, 1.0) * (MARQUEE_MAX_SPEED - MARQUEE_MIN_SPEED))
                .clamp(MARQUEE_MIN_SPEED, MARQUEE_MAX_SPEED)
        };
        if y < top + MARQUEE_EDGE {
            if offset <= 0.5 {
                return None;
            }
            let depth = (top + MARQUEE_EDGE - y).clamp(0.0, MARQUEE_EDGE);
            Some((-1, speed_for(depth)))
        } else if y > bottom - MARQUEE_EDGE {
            if offset >= max_offset - 0.5 {
                return None;
            }
            let depth = (y - (bottom - MARQUEE_EDGE)).clamp(0.0, MARQUEE_EDGE);
            Some((1, speed_for(depth)))
        } else {
            None
        }
    }

    pub(crate) fn update_marquee(
        &mut self,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) -> Option<(i8, f32)> {
        let (start_cx, start_cy, moved, focus_hit) = {
            let mut guard = self.marquee.borrow_mut();
            let state = guard.as_mut()?;
            state.cur_x = x;
            state.cur_y = y;
            state.moved = state.moved
                || (x - state.start_x).abs() > MARQUEE_DRAG_THRESHOLD
                || (y - state.start_y).abs() > MARQUEE_DRAG_THRESHOLD;
            (state.start_cx, state.start_cy, state.moved, state.focus_hit)
        };
        if !moved {
            return None;
        }
        let list = self.tab().list.clone();
        let vp = list.viewport_bounds();
        let left = f32::from(vp.origin.x);
        let top = f32::from(vp.origin.y);
        let width = f32::from(vp.size.width).max(0.0);
        let height = f32::from(vp.size.height).max(0.0);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let view_mode = self.tab().view_mode;
        let columns = self.columns_for(view_mode, width).max(1);
        let (_, row_h) = self.cell_size_for(view_mode);
        let cell_w = if view_mode.is_icons() {
            width / columns as f32
        } else {
            width
        };
        let count = self.tab().visible.len();
        let total_rows = if view_mode.is_icons() {
            count.div_ceil(columns)
        } else {
            count
        };
        let offset = Self::list_scroll_offset(&list);
        let max_offset = Self::list_max_offset(&list, total_rows, row_h, height);
        let scroll = self.marquee_scroll_at(y, top, height, offset, max_offset);
        let cur_cx = x - left;
        let cur_cy = y - top + offset;
        let content_rect = RectF::from_points(start_cx, start_cy, cur_cx, cur_cy);
        let view_rect = RectF {
            left: content_rect.left,
            top: content_rect.top - offset,
            right: content_rect.right,
            bottom: content_rect.bottom - offset,
        };
        let paint_rect = RectF {
            left: left + content_rect.left,
            top: top + content_rect.top - offset,
            right: left + content_rect.right,
            bottom: top + content_rect.bottom - offset,
        };
        let metrics = ListMetrics {
            view_mode,
            columns,
            cell_w,
            row_h,
            offset,
            count,
        };
        let hit_ixs = metrics.hit_indices(&view_rect);
        let (base, mut old_hits) = {
            let mut guard = self.marquee.borrow_mut();
            let Some(state) = guard.as_mut() else {
                return scroll;
            };
            let old_hits = std::mem::take(&mut state.last_hits);
            (state.base_selected.clone(), old_hits)
        };
        let mut hits = HashSet::with_capacity(hit_ixs.len());
        let mut new_focus = None;
        let mut changed;
        {
            let tab = self.tab_mut();
            for &ix in &hit_ixs {
                if let Some(&entry_ix) = tab.visible.get(ix) {
                    hits.insert(tab.entries[entry_ix].path.clone());
                }
            }
            changed = apply_marquee_hits(&mut tab.selected, &base, &mut old_hits, hits);
            if focus_hit.is_none()
                && let Some(&first) = hit_ixs.first()
            {
                if tab.focus != Some(first) || tab.anchor != Some(first) {
                    tab.focus = Some(first);
                    tab.anchor = Some(first);
                    changed = true;
                }
                new_focus = Some(first);
            }
        }
        if let Some(state) = self.marquee.borrow_mut().as_mut() {
            state.last_hits = old_hits;
            state.paint_rect = Some(paint_rect);
            if let Some(first) = new_focus {
                state.focus_hit = Some(first);
            }
        }
        if changed {
            cx.notify();
        }
        scroll
    }

    pub(crate) fn auto_scroll_marquee(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((x, y)) = self
            .marquee
            .borrow()
            .as_ref()
            .map(|state| (state.cur_x, state.cur_y))
        else {
            return false;
        };
        let list = self.tab().list.clone();
        let vp = list.viewport_bounds();
        let width = f32::from(vp.size.width).max(0.0);
        let height = f32::from(vp.size.height).max(0.0);
        if width <= 0.0 || height <= 0.0 {
            return false;
        }
        let view_mode = self.tab().view_mode;
        let columns = self.columns_for(view_mode, width).max(1);
        let (_, row_h) = self.cell_size_for(view_mode);
        let count = self.tab().visible.len();
        let total_rows = if view_mode.is_icons() {
            count.div_ceil(columns)
        } else {
            count
        };
        let offset = Self::list_scroll_offset(&list);
        let max_offset = Self::list_max_offset(&list, total_rows, row_h, height);
        let top = f32::from(vp.origin.y);
        let Some((dir, speed)) = self.marquee_scroll_at(y, top, height, offset, max_offset) else {
            return false;
        };
        let target = (offset + dir as f32 * speed).clamp(0.0, max_offset);
        if (target - offset).abs() < 0.01 {
            return false;
        }
        list.set_offset_from_scrollbar(point(px(0.), px(-target)));
        let _ = self.update_marquee(x, y, cx);
        true
    }

    pub(crate) fn finish_marquee(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        if self.marquee.borrow().is_none() {
            return;
        }
        self.update_marquee(x, y, cx);
        self.marquee.borrow_mut().take();
        self.pending_click = None;
        self.flush_pending_dir_refresh(cx);
        cx.notify();
    }

    pub(crate) fn open_context_menu(
        &mut self,
        pos: Point<Pixels>,
        target: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.open_context_menu_at(None, pos, target, cx);
    }

    #[allow(dead_code)]
    pub(crate) fn open_context_menu_anchored(
        &mut self,
        anchor: MenuAnchor,
        target: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let pos = anchor_fallback(anchor);
        self.open_context_menu_at(Some(anchor), pos, target, cx);
    }

    pub(crate) fn open_context_menu_keyboard(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let target = self.selected_paths().into_iter().next();
        self.open_context_menu_at(None, point(px(320.), px(220.)), target, cx);
    }

    fn view_menu_items(&self) -> Vec<MenuItem> {
        let tab = self.tab();
        let current = tab.view_mode;
        let show_hidden = tab.show_hidden;
        let show_extensions = tab.show_extensions;
        let mut items = Vec::new();
        for mode in ViewMode::ALL {
            let icon = match mode {
                ViewMode::Details => "text_description",
                ViewMode::List => "document",
                ViewMode::LargeIcons | ViewMode::MediumIcons | ViewMode::SmallIcons => "image",
            };
            items.push(menu_item(
                mode.label(),
                Some(icon),
                None,
                MenuAction::SetView(mode),
                true,
                mode == current,
                false,
            ));
        }
        let icon_size = self.settings.icon_size;
        items.push(menu_item(
            "Acercar",
            Some("add"),
            Some("Ctrl++"),
            MenuAction::ZoomIn,
            icon_size < ICON_SIZE_MAX - 0.5,
            false,
            true,
        ));
        items.push(menu_item(
            "Alejar",
            Some("subtract"),
            Some("Ctrl+-"),
            MenuAction::ZoomOut,
            icon_size > ICON_SIZE_MIN + 0.5,
            false,
            false,
        ));
        items.push(menu_item(
            "Tamaño normal",
            Some("maximize"),
            Some("Ctrl+0"),
            MenuAction::ZoomReset,
            (icon_size - ICON_SIZE_DEFAULT).abs() > 0.5,
            false,
            false,
        ));
        items.push(menu_item(
            "Mostrar archivos ocultos",
            Some("eye"),
            None,
            MenuAction::ToggleHidden,
            true,
            show_hidden,
            true,
        ));
        items.push(menu_item(
            "Mostrar extensiones",
            Some("eye"),
            None,
            MenuAction::ToggleExtensions,
            true,
            show_extensions,
            false,
        ));
        items.push(menu_item(
            "Panel de detalles",
            Some("text_description"),
            Some("Alt+Mayús+P"),
            MenuAction::ToggleDetailsPane,
            true,
            self.details_pane,
            true,
        ));
        items.push(menu_item(
            "Panel de vista previa",
            Some("eye"),
            Some("Alt+P"),
            MenuAction::TogglePreviewPane,
            true,
            self.preview_pane,
            false,
        ));
        items
    }

    fn sort_menu_items(&self) -> Vec<MenuItem> {
        let tab = self.tab();
        let (key, asc, folders_first) = (tab.sort_key, tab.sort_asc, tab.folders_first);
        let mut items = Vec::new();
        for (label, sort_key) in [
            ("Nombre", SortKey::Name),
            ("Fecha de modificación", SortKey::Modified),
            ("Fecha de creación", SortKey::Created),
            ("Fecha de acceso", SortKey::Accessed),
            ("Tipo", SortKey::Type),
            ("Tamaño", SortKey::Size),
        ] {
            items.push(menu_item(
                label,
                Some("arrow_sort"),
                None,
                MenuAction::SetSort(sort_key, true),
                true,
                key == sort_key,
                false,
            ));
        }
        items.push(menu_item(
            "Ascendente",
            Some("chevron_up"),
            None,
            MenuAction::SetSort(key, true),
            true,
            asc,
            true,
        ));
        items.push(menu_item(
            "Descendente",
            Some("chevron_down"),
            None,
            MenuAction::SetSort(key, false),
            true,
            !asc,
            false,
        ));
        items.push(menu_item(
            "Carpetas primero",
            Some("folder"),
            None,
            MenuAction::ToggleFoldersFirst,
            true,
            folders_first,
            true,
        ));
        items
    }

    fn uca_menu_items(&self, files: &[uca::UcaFile], working_dir: PathBuf) -> Vec<MenuItem> {
        let paths: Vec<PathBuf> = files.iter().map(|file| file.path.clone()).collect();
        let mut groups: Vec<(String, Vec<MenuItem>)> = Vec::new();
        for action in uca::load_actions() {
            if !action.matches_files(files) {
                continue;
            }
            let group = if action.submenu.trim().is_empty() {
                "Acciones personalizadas".to_string()
            } else {
                action.submenu.replace('/', " › ")
            };
            let icon = uca_icon(&action.icon);
            let item = menu_item(
                &action.name,
                Some(icon),
                None,
                MenuAction::RunUca {
                    action: Box::new(action.clone()),
                    files: paths.clone(),
                    working_dir: working_dir.clone(),
                },
                true,
                false,
                false,
            );
            if let Some(existing) = groups.iter_mut().find(|(name, _)| *name == group) {
                existing.1.push(item);
            } else {
                groups.push((group, vec![item]));
            }
        }
        groups
            .into_iter()
            .map(|(name, items)| menu_item_submenu(&name, Some("app_generic"), items, true, false))
            .collect()
    }

    fn template_menu_items(&self) -> Vec<MenuItem> {
        let Some(dir) = templates::templates_dir() else {
            return Vec::new();
        };
        templates::list_templates(&dir)
            .into_iter()
            .map(|entry| {
                let icon = if entry.is_dir {
                    "folder"
                } else {
                    let ext = entry
                        .name
                        .rsplit_once('.')
                        .map(|(_, ext)| ext.to_ascii_lowercase())
                        .unwrap_or_default();
                    fs::file_icon_name(false, false, &ext)
                };
                menu_item(
                    &entry.name,
                    Some(icon),
                    None,
                    MenuAction::NewFromTemplate(entry.path),
                    true,
                    false,
                    false,
                )
            })
            .collect()
    }

    fn new_menu_items(&self) -> Vec<MenuItem> {
        vec![
            menu_item(
                "Carpeta",
                Some("folder_add"),
                Some("Ctrl+Mayús+N"),
                MenuAction::NewFolder,
                true,
                false,
                false,
            ),
            menu_item(
                "Documento de texto",
                Some("document"),
                None,
                MenuAction::NewFile,
                true,
                false,
                false,
            ),
            menu_item(
                "Documento Markdown",
                Some("document"),
                None,
                MenuAction::NewMarkdown,
                true,
                false,
                false,
            ),
            menu_item(
                "Hoja de cálculo CSV",
                Some("table"),
                None,
                MenuAction::NewCsv,
                true,
                false,
                false,
            ),
            menu_item(
                "Documento JSON",
                Some("document"),
                None,
                MenuAction::NewJson,
                true,
                false,
                false,
            ),
            menu_item(
                "Carpeta comprimida (en zip)",
                Some("archive"),
                None,
                MenuAction::NewZip,
                true,
                false,
                false,
            ),
            menu_item(
                "Acceso directo",
                Some("app_generic"),
                None,
                MenuAction::NewShortcut,
                true,
                false,
                false,
            ),
        ]
    }

    fn compress_menu_items(&self, enabled: bool) -> Vec<MenuItem> {
        vec![
            menu_item(
                "Archivo ZIP (.zip)",
                Some("archive"),
                None,
                MenuAction::Compress,
                enabled,
                false,
                false,
            ),
            menu_item(
                "Archivo 7z (.7z)",
                Some("archive"),
                None,
                MenuAction::Compress7z,
                enabled,
                false,
                false,
            ),
            menu_item(
                "Archivo TAR (.tar)",
                Some("archive"),
                None,
                MenuAction::CompressTar,
                enabled,
                false,
                false,
            ),
            menu_item(
                "Archivo TAR.GZ (.tar.gz)",
                Some("archive"),
                None,
                MenuAction::CompressTarGz,
                enabled,
                false,
                false,
            ),
        ]
    }

    fn open_context_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        target: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let has_clip = self.clipboard.is_some()
            || cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .is_some_and(|text| !ops::parse_clipboard_paths(&text).0.is_empty());
        let selected = self.selected_paths();
        let in_trash = self.tab().path.starts_with(places::trash_dir())
            || target
                .as_ref()
                .is_some_and(|path| path.starts_with(places::trash_dir()));
        let mut items = Vec::new();
        if let Some(path) = target {
            let multi = selected.len() > 1 && selected.contains(&path);
            if in_trash {
                items.push(menu_item(
                    "Restaurar",
                    Some("arrow_clockwise"),
                    None,
                    MenuAction::RestoreFromTrash,
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Eliminar permanentemente",
                    Some("delete"),
                    Some("Mayús+Supr"),
                    MenuAction::Delete,
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Copiar como ruta de acceso",
                    Some("copy"),
                    Some("Ctrl+Mayús+C"),
                    if multi {
                        MenuAction::CopyPathSelection
                    } else {
                        MenuAction::CopyPath(path.clone())
                    },
                    true,
                    false,
                    true,
                ));
                let properties_action = if multi {
                    MenuAction::PropertiesSelection
                } else {
                    MenuAction::Properties(path.clone())
                };
                items.push(menu_item(
                    "Propiedades",
                    Some("info"),
                    Some("Alt+Enter"),
                    properties_action,
                    true,
                    false,
                    true,
                ));
            } else {
                let is_dir = path.is_dir();
                let is_archive = !is_dir && ArchiveFormat::from_path(&path).is_some();
                let executable = !is_dir && is_executable_file(&path);
                let pinned = self.pinned.contains(&path);
                let favorite = self.favorites.contains(&path);
                items.push(menu_item(
                    "Abrir",
                    Some(if is_dir { "folder_open" } else { "document" }),
                    Some("Enter"),
                    MenuAction::Open(path.clone()),
                    true,
                    false,
                    false,
                ));
                if executable {
                    items.push(menu_item(
                        "Ejecutar",
                        Some("play"),
                        None,
                        MenuAction::Execute(path.clone()),
                        true,
                        false,
                        false,
                    ));
                }
                if !is_dir {
                    items.push(menu_item(
                        "Abrir con…",
                        Some("app_generic"),
                        None,
                        MenuAction::OpenWith(path.clone()),
                        true,
                        false,
                        false,
                    ));
                }
                items.push(menu_item(
                    "Abrir en una pestaña nueva",
                    Some("add"),
                    None,
                    MenuAction::OpenInNewTab(path.clone()),
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Abrir en una ventana nueva",
                    Some("square_multiple"),
                    None,
                    MenuAction::OpenInNewWindow(path.clone()),
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Abrir en Terminal",
                    Some("code"),
                    None,
                    MenuAction::OpenTerminal(path.clone()),
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Cortar",
                    Some("cut"),
                    Some("Ctrl+X"),
                    MenuAction::Cut,
                    true,
                    false,
                    true,
                ));
                items.push(menu_item(
                    "Copiar",
                    Some("copy"),
                    Some("Ctrl+C"),
                    MenuAction::Copy,
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Cambiar nombre",
                    Some("rename"),
                    Some("F2"),
                    MenuAction::Rename,
                    true,
                    false,
                    false,
                ));
                if multi || selected.len() >= 2 {
                    items.push(menu_item(
                        "Renombrar en lote…",
                        Some("rename"),
                        None,
                        MenuAction::BulkRename,
                        selected.len() >= 2,
                        false,
                        false,
                    ));
                }
                items.push(menu_item(
                    "Compartir",
                    Some("share"),
                    None,
                    MenuAction::Share,
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Eliminar",
                    Some("delete"),
                    Some("Supr"),
                    MenuAction::Delete,
                    true,
                    false,
                    false,
                ));
                if pinned {
                    items.push(menu_item(
                        "Desanclar de Inicio",
                        Some("home"),
                        None,
                        MenuAction::UnpinFromHome(path.clone()),
                        true,
                        false,
                        true,
                    ));
                } else {
                    items.push(menu_item(
                        "Anclar a Inicio",
                        Some("home"),
                        None,
                        MenuAction::PinToHome(path.clone()),
                        true,
                        false,
                        true,
                    ));
                }
                if favorite {
                    items.push(menu_item(
                        "Quitar de Favoritos",
                        Some("checkmark_circle"),
                        None,
                        MenuAction::RemoveFavorite(path.clone()),
                        true,
                        false,
                        false,
                    ));
                } else {
                    items.push(menu_item(
                        "Agregar a Favoritos",
                        Some("checkmark_circle"),
                        None,
                        MenuAction::AddFavorite(path.clone()),
                        true,
                        false,
                        false,
                    ));
                }
                items.push(menu_item_submenu(
                    "Comprimir en",
                    Some("archive"),
                    self.compress_menu_items(!selected.is_empty()),
                    !selected.is_empty(),
                    true,
                ));
                if is_archive {
                    items.push(menu_item(
                        "Extraer todo",
                        Some("folder_open"),
                        None,
                        MenuAction::Extract(path.clone()),
                        true,
                        false,
                        false,
                    ));
                    items.push(menu_item(
                        "Extraer aquí",
                        Some("folder_open"),
                        None,
                        MenuAction::ExtractHere(path.clone()),
                        true,
                        false,
                        false,
                    ));
                }
                items.push(menu_item(
                    "Copiar como ruta de acceso",
                    Some("copy"),
                    Some("Ctrl+Mayús+C"),
                    if multi {
                        MenuAction::CopyPathSelection
                    } else {
                        MenuAction::CopyPath(path.clone())
                    },
                    true,
                    false,
                    true,
                ));
                items.push(menu_item(
                    "Eliminar permanentemente",
                    Some("delete"),
                    Some("Mayús+Supr"),
                    MenuAction::DeletePermanent,
                    true,
                    false,
                    false,
                ));
                let properties_action = if multi {
                    MenuAction::PropertiesSelection
                } else {
                    MenuAction::Properties(path.clone())
                };
                items.push(menu_item(
                    "Propiedades",
                    Some("info"),
                    Some("Alt+Enter"),
                    properties_action,
                    true,
                    false,
                    true,
                ));
                let uca_files: Vec<uca::UcaFile> = if multi || selected.contains(&path) {
                    selected
                        .iter()
                        .map(|selected_path| uca::UcaFile::from_path(selected_path))
                        .collect()
                } else {
                    vec![uca::UcaFile::from_path(&path)]
                };
                let working_dir = path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| self.tab().path.clone());
                items.extend(self.uca_menu_items(&uca_files, working_dir));
            }
        } else {
            let current = self.tab().path.clone();
            let has_undo = !self.undo_stack.is_empty();
            let has_redo = !self.redo_stack.is_empty();
            items.push(menu_item_submenu(
                "Ver",
                Some("eye"),
                self.view_menu_items(),
                true,
                false,
            ));
            items.push(menu_item_submenu(
                "Ordenar por",
                Some("arrow_sort"),
                self.sort_menu_items(),
                true,
                false,
            ));
            items.push(menu_item(
                "Actualizar",
                Some("arrow_clockwise"),
                Some("F5"),
                MenuAction::Refresh,
                true,
                false,
                false,
            ));
            if in_trash {
                items.push(menu_item(
                    "Vaciar la Papelera de reciclaje",
                    Some("delete"),
                    None,
                    MenuAction::EmptyTrash,
                    trash_has_items(),
                    false,
                    true,
                ));
            } else {
                items.push(menu_item_submenu(
                    "Nuevo",
                    Some("add"),
                    self.new_menu_items(),
                    true,
                    true,
                ));
                let template_items = self.template_menu_items();
                if !template_items.is_empty() {
                    items.push(menu_item_submenu(
                        "Nuevo desde plantilla",
                        Some("document_add"),
                        template_items,
                        true,
                        false,
                    ));
                }
                items.push(menu_item(
                    "Pegar",
                    Some("clipboard_paste"),
                    Some("Ctrl+V"),
                    MenuAction::Paste,
                    has_clip,
                    false,
                    true,
                ));
                items.push(menu_item(
                    "Deshacer",
                    Some("arrow_left"),
                    Some("Ctrl+Z"),
                    MenuAction::Undo,
                    has_undo,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Rehacer",
                    Some("arrow_right"),
                    Some("Ctrl+Y"),
                    MenuAction::Redo,
                    has_redo,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Abrir en Terminal",
                    Some("code"),
                    None,
                    MenuAction::OpenTerminal(current.clone()),
                    true,
                    false,
                    true,
                ));
                items.push(menu_item(
                    "Seleccionar todo",
                    Some("checkmark"),
                    Some("Ctrl+A"),
                    MenuAction::SelectAll,
                    true,
                    false,
                    true,
                ));
                items.push(menu_item(
                    "Invertir selección",
                    Some("checkmark_circle"),
                    None,
                    MenuAction::InvertSelection,
                    true,
                    false,
                    false,
                ));
                items.push(menu_item(
                    "Seleccionar por patrón…",
                    Some("checkmark_circle"),
                    Some("Ctrl+S"),
                    MenuAction::SelectByPattern,
                    true,
                    false,
                    false,
                ));
                if selected.len() >= 2 {
                    items.push(menu_item(
                        "Renombrar en lote…",
                        Some("rename"),
                        None,
                        MenuAction::BulkRename,
                        true,
                        false,
                        false,
                    ));
                }
                items.push(menu_item(
                    "Copiar como ruta de acceso",
                    Some("copy"),
                    Some("Ctrl+Mayús+C"),
                    MenuAction::CopyPath(current.clone()),
                    true,
                    false,
                    true,
                ));
                items.push(menu_item(
                    "Propiedades",
                    Some("info"),
                    None,
                    MenuAction::Properties(current),
                    true,
                    false,
                    true,
                ));
                let uca_dir = self.tab().path.clone();
                let uca_files = vec![uca::UcaFile::from_path(&uca_dir)];
                items.extend(self.uca_menu_items(&uca_files, uca_dir));
            }
        }
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn open_new_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let pos = anchor_fallback(anchor);
        self.open_new_menu_at(Some(anchor), pos, cx);
    }

    #[allow(dead_code)]
    fn open_new_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.in_trash() {
            return;
        }
        self.finish_rename(cx);
        let items = self.new_menu_items();
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    pub(crate) fn open_sort_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let pos = anchor_fallback(anchor);
        self.open_sort_menu_at(Some(anchor), pos, cx);
    }

    fn open_sort_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let items = self.sort_menu_items();
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    pub(crate) fn open_view_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let pos = anchor_fallback(anchor);
        self.open_view_menu_at(Some(anchor), pos, cx);
    }

    fn open_view_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let items = self.view_menu_items();
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    pub(crate) fn open_more_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let pos = anchor_fallback(anchor);
        self.open_more_menu_at(Some(anchor), pos, cx);
    }

    fn open_more_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let selected = self.selected_paths();
        let in_trash = self.tab().path.starts_with(places::trash_dir());
        let current = self.tab().path.clone();
        let has_undo = !self.undo_stack.is_empty();
        let has_redo = !self.redo_stack.is_empty();
        let mut items = vec![
            menu_item(
                "Deshacer",
                Some("arrow_left"),
                Some("Ctrl+Z"),
                MenuAction::Undo,
                has_undo,
                false,
                false,
            ),
            menu_item(
                "Rehacer",
                Some("arrow_right"),
                Some("Ctrl+Y"),
                MenuAction::Redo,
                has_redo,
                false,
                false,
            ),
            menu_item(
                "Seleccionar todo",
                Some("checkmark"),
                Some("Ctrl+A"),
                MenuAction::SelectAll,
                true,
                false,
                true,
            ),
            menu_item(
                "Ninguno",
                Some("dismiss"),
                None,
                MenuAction::SelectNone,
                !selected.is_empty(),
                false,
                false,
            ),
            menu_item(
                "Invertir selección",
                Some("checkmark_circle"),
                None,
                MenuAction::InvertSelection,
                true,
                false,
                false,
            ),
            menu_item(
                "Seleccionar por patrón…",
                Some("search"),
                Some("Ctrl+S"),
                MenuAction::SelectByPattern,
                true,
                false,
                false,
            ),
            menu_item(
                "Renombrar en lote…",
                Some("rename"),
                None,
                MenuAction::BulkRename,
                selected.len() >= 2,
                false,
                false,
            ),
            menu_item(
                "Copiar como ruta de acceso",
                Some("copy"),
                Some("Ctrl+Mayús+C"),
                MenuAction::CopyPathSelection,
                true,
                false,
                true,
            ),
            menu_item(
                "Actualizar",
                Some("arrow_clockwise"),
                Some("F5"),
                MenuAction::Refresh,
                true,
                false,
                true,
            ),
            menu_item(
                "Nueva pestaña",
                Some("add"),
                Some("Ctrl+T"),
                MenuAction::NewTab,
                true,
                false,
                false,
            ),
            menu_item(
                "Cerrar pestaña",
                Some("dismiss"),
                Some("Ctrl+W"),
                MenuAction::CloseTab,
                true,
                false,
                false,
            ),
            menu_item(
                "Duplicar pestaña",
                Some("square_multiple"),
                None,
                MenuAction::DuplicateTab,
                true,
                false,
                false,
            ),
            menu_item(
                "Cerrar las demás pestañas",
                Some("dismiss"),
                None,
                MenuAction::CloseOtherTabs,
                self.tabs.len() > 1,
                false,
                false,
            ),
            menu_item(
                "Cerrar pestañas a la derecha",
                Some("dismiss"),
                None,
                MenuAction::CloseTabsRight,
                self.active + 1 < self.tabs.len(),
                false,
                false,
            ),
            menu_item(
                "Reabrir pestaña cerrada",
                Some("arrow_clockwise"),
                Some("Ctrl+Mayús+T"),
                MenuAction::ReopenClosedTab,
                !self.closed_tabs.is_empty(),
                false,
                false,
            ),
            menu_item(
                "Panel de detalles",
                Some("text_description"),
                Some("Alt+Mayús+P"),
                MenuAction::ToggleDetailsPane,
                true,
                self.details_pane,
                true,
            ),
            menu_item(
                "Panel de vista previa",
                Some("eye"),
                Some("Alt+P"),
                MenuAction::TogglePreviewPane,
                true,
                self.preview_pane,
                false,
            ),
            menu_item(
                "Configuración",
                Some("app_generic"),
                Some("Ctrl+,"),
                MenuAction::OpenSettings,
                true,
                false,
                true,
            ),
        ];
        if !in_trash {
            items.push(menu_item_submenu(
                "Nuevo",
                Some("add"),
                self.new_menu_items(),
                true,
                true,
            ));
            let template_items = self.template_menu_items();
            if !template_items.is_empty() {
                items.push(menu_item_submenu(
                    "Nuevo desde plantilla",
                    Some("document_add"),
                    template_items,
                    true,
                    false,
                ));
            }
            items.push(menu_item(
                "Abrir en Terminal",
                Some("code"),
                None,
                MenuAction::OpenTerminal(current.clone()),
                true,
                false,
                true,
            ));
        }
        if in_trash {
            items.push(menu_item(
                "Vaciar la Papelera de reciclaje",
                Some("delete"),
                None,
                MenuAction::EmptyTrash,
                trash_has_items(),
                false,
                true,
            ));
        }
        items.push(menu_item(
            "Propiedades",
            Some("info"),
            Some("Alt+Enter"),
            MenuAction::PropertiesSelection,
            true,
            false,
            true,
        ));
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    pub(crate) fn open_search_options_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        let pos = anchor_fallback(anchor);
        self.open_search_options_menu_at(Some(anchor), pos, cx);
    }

    fn open_search_options_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tab();
        let scope = tab.search_scope;
        let has_query = !tab.filter.trim().is_empty();
        let items = vec![
            menu_item(
                SearchScope::CurrentFolder.label(),
                Some("folder"),
                None,
                MenuAction::SetSearchScope(SearchScope::CurrentFolder),
                true,
                scope == SearchScope::CurrentFolder,
                false,
            ),
            menu_item(
                SearchScope::AllSubfolders.label(),
                Some("search"),
                None,
                MenuAction::SetSearchScope(SearchScope::AllSubfolders),
                true,
                scope == SearchScope::AllSubfolders,
                false,
            ),
            menu_item(
                "Borrar búsqueda",
                Some("dismiss"),
                Some("Esc"),
                MenuAction::ClearSearch,
                has_query,
                false,
                true,
            ),
        ];
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    pub(crate) fn open_place_menu(
        &mut self,
        anchor: MenuAnchor,
        place_ix: usize,
        cx: &mut Context<Self>,
    ) {
        let pos = anchor_fallback(anchor);
        self.open_place_menu_at(Some(anchor), pos, place_ix, cx);
    }

    fn open_place_menu_at(
        &mut self,
        anchor: Option<MenuAnchor>,
        pos: Point<Pixels>,
        place_ix: usize,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(cx);
        let Some(place) = self.places.get(place_ix).cloned() else {
            return;
        };
        let pinned = self.pinned.contains(&place.path);
        let favorite = self.favorites.contains(&place.path);
        let available = !place.path.as_os_str().is_empty();
        let mountable = !place.mounted
            && matches!(place.kind, PlaceKind::Device | PlaceKind::Network)
            && (place.can_mount || place.activation_root.is_some() || place.device.is_some());
        let mut items = Vec::new();
        if mountable {
            items.push(menu_item(
                "Montar",
                Some(place.icon),
                None,
                MenuAction::Mount(
                    place
                        .activation_root
                        .clone()
                        .or_else(|| place.device.clone())
                        .unwrap_or_default(),
                ),
                true,
                false,
                false,
            ));
        }
        items.extend([
            menu_item(
                "Abrir",
                Some(place.icon),
                None,
                MenuAction::Open(place.path.clone()),
                available,
                false,
                false,
            ),
            menu_item(
                "Abrir en una pestaña nueva",
                Some("add"),
                None,
                MenuAction::OpenInNewTab(place.path.clone()),
                available,
                false,
                false,
            ),
            menu_item(
                "Abrir en una ventana nueva",
                Some("square_multiple"),
                None,
                MenuAction::OpenInNewWindow(place.path.clone()),
                available,
                false,
                false,
            ),
            menu_item(
                "Abrir en Terminal",
                Some("code"),
                None,
                MenuAction::OpenTerminal(place.path.clone()),
                available && place.kind != PlaceKind::Trash,
                false,
                false,
            ),
            menu_item(
                "Copiar como ruta de acceso",
                Some("copy"),
                None,
                MenuAction::CopyPath(place.path.clone()),
                available,
                false,
                true,
            ),
        ]);
        if place.kind == PlaceKind::Trash {
            items.push(menu_item(
                "Vaciar la Papelera de reciclaje",
                Some("delete"),
                None,
                MenuAction::EmptyTrash,
                trash_has_items(),
                false,
                true,
            ));
        }
        if available
            && !matches!(
                place.kind,
                PlaceKind::Home | PlaceKind::Trash | PlaceKind::Root
            )
        {
            if pinned {
                items.push(menu_item(
                    "Desanclar de Inicio",
                    Some("home"),
                    None,
                    MenuAction::UnpinFromHome(place.path.clone()),
                    true,
                    false,
                    true,
                ));
            } else {
                items.push(menu_item(
                    "Anclar a Inicio",
                    Some("home"),
                    None,
                    MenuAction::PinToHome(place.path.clone()),
                    true,
                    false,
                    true,
                ));
            }
            if favorite {
                items.push(menu_item(
                    "Quitar de Favoritos",
                    Some("checkmark_circle"),
                    None,
                    MenuAction::RemoveFavorite(place.path.clone()),
                    true,
                    false,
                    false,
                ));
            } else {
                items.push(menu_item(
                    "Agregar a Favoritos",
                    Some("checkmark_circle"),
                    None,
                    MenuAction::AddFavorite(place.path.clone()),
                    true,
                    false,
                    false,
                ));
            }
        }
        if place.can_eject {
            items.push(menu_item(
                "Expulsar",
                Some("hard_drive"),
                None,
                MenuAction::Eject(place.path.clone()),
                true,
                false,
                true,
            ));
        }
        if place.can_unmount {
            items.push(menu_item(
                "Desmontar",
                Some("hard_drive"),
                None,
                MenuAction::Unmount(place.path.clone()),
                true,
                false,
                place.can_eject,
            ));
        }
        items.push(menu_item(
            "Propiedades",
            Some("info"),
            None,
            MenuAction::Properties(place.path.clone()),
            available,
            false,
            true,
        ));
        self.push_root_menu(pos, items, anchor);
        cx.notify();
    }

    pub(crate) fn open_tab_panel(&mut self, viewport_h: f32, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        self.search_active = false;
        self.search_selection = None;
        let highlight = if self.tabs.is_empty() {
            None
        } else {
            Some(self.active.min(self.tabs.len() - 1))
        };
        self.tab_panel = Some(TabPanelState {
            highlight,
            ..Default::default()
        });
        self.tab_panel_max_scroll.set(0.0);
        self.ensure_tab_panel_highlight_visible(viewport_h);
        cx.notify();
    }

    pub(crate) fn close_tab_panel(&mut self, cx: &mut Context<Self>) {
        if self.tab_panel.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn toggle_tab_panel(&mut self, viewport_h: f32, cx: &mut Context<Self>) {
        if self.tab_panel.is_some() {
            self.close_tab_panel(cx);
        } else {
            self.open_tab_panel(viewport_h, cx);
        }
    }

    pub(crate) fn set_tab_panel_hover(
        &mut self,
        pos: usize,
        viewport_h: f32,
        cx: &mut Context<Self>,
    ) {
        let changed = if let Some(panel) = self.tab_panel.as_mut() {
            if panel.highlight == Some(pos) {
                false
            } else {
                panel.highlight = Some(pos);
                true
            }
        } else {
            return;
        };
        if changed {
            self.ensure_tab_panel_highlight_visible(viewport_h);
            cx.notify();
        }
    }

    pub(crate) fn filtered_tab_indices(&self) -> Vec<usize> {
        let query = self
            .tab_panel
            .as_ref()
            .map(|panel| panel.query.as_str())
            .unwrap_or("");
        filter_tabs(&self.tabs, query)
    }

    pub(crate) fn edit_tab_panel_text(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut String, &mut usize, &mut Option<(usize, usize)>),
    ) {
        let changed = {
            let Some(panel) = self.tab_panel.as_mut() else {
                return;
            };
            let mut text = panel.query.clone();
            let mut cursor = panel.cursor.min(text.len());
            while !text.is_char_boundary(cursor) {
                cursor -= 1;
            }
            let mut selection = panel.selection.and_then(|(start, end)| {
                let start = start.min(text.len());
                let end = end.min(text.len());
                if start < end {
                    Some((start, end))
                } else {
                    None
                }
            });
            edit(&mut text, &mut cursor, &mut selection);
            let changed = text != panel.query;
            panel.query = text;
            panel.cursor = cursor;
            panel.selection = selection;
            changed
        };
        if changed {
            let query = self
                .tab_panel
                .as_ref()
                .map(|panel| panel.query.clone())
                .unwrap_or_default();
            let filtered = filter_tabs(&self.tabs, &query);
            if let Some(panel) = self.tab_panel.as_mut() {
                panel.highlight = if filtered.is_empty() { None } else { Some(0) };
                panel.scroll = 0.0;
            }
        }
        cx.notify();
    }

    pub(crate) fn set_tab_panel_query(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(panel) = self.tab_panel.as_mut() else {
            return;
        };
        panel.cursor = query.len();
        panel.query = query;
        panel.selection = None;
        let filtered = self
            .tab_panel
            .as_ref()
            .map(|panel| filter_tabs(&self.tabs, &panel.query))
            .unwrap_or_default();
        if let Some(panel) = self.tab_panel.as_mut() {
            panel.highlight = if filtered.is_empty() { None } else { Some(0) };
            panel.scroll = 0.0;
        }
        cx.notify();
    }

    pub(crate) fn scroll_tab_panel(&mut self, delta: f32, cx: &mut Context<Self>) {
        if !delta.is_finite() {
            return;
        }
        let max = self.tab_panel_max_scroll.get();
        let Some(panel) = self.tab_panel.as_mut() else {
            return;
        };
        let next = (panel.scroll - delta).clamp(0.0, max);
        if (next - panel.scroll).abs() > 0.01 {
            panel.scroll = next;
            cx.notify();
        }
    }

    pub(crate) fn set_tab_panel_scroll(&mut self, value: f32, cx: &mut Context<Self>) {
        let max = self.tab_panel_max_scroll.get();
        let value = if value.is_finite() {
            value.clamp(0.0, max)
        } else {
            0.0
        };
        let Some(panel) = self.tab_panel.as_mut() else {
            return;
        };
        if (panel.scroll - value).abs() > 0.01 {
            panel.scroll = value;
            cx.notify();
        }
    }

    fn ensure_tab_panel_highlight_visible(&mut self, viewport_h: f32) {
        let len = self.filtered_tab_indices().len();
        let Some(panel) = self.tab_panel.as_mut() else {
            return;
        };
        if len == 0 {
            panel.highlight = None;
            panel.scroll = 0.0;
            return;
        }
        let next = panel.highlight.unwrap_or(0).min(len - 1);
        panel.highlight = Some(next);
        let list_h = tab_panel_list_height(len, viewport_h);
        let max_scroll = tab_panel_max_scroll(len, viewport_h);
        let row_top = next as f32 * TAB_PANEL_ROW_H;
        let row_bottom = row_top + TAB_PANEL_ROW_H;
        if row_top < panel.scroll {
            panel.scroll = row_top;
        }
        if row_bottom > panel.scroll + list_h {
            panel.scroll = row_bottom - list_h;
        }
        panel.scroll = panel.scroll.clamp(0.0, max_scroll);
    }

    pub(crate) fn move_tab_panel_highlight(
        &mut self,
        step: isize,
        viewport_h: f32,
        cx: &mut Context<Self>,
    ) {
        let len = self.filtered_tab_indices().len();
        if len == 0 {
            return;
        }
        let Some(panel) = self.tab_panel.as_mut() else {
            return;
        };
        let current = panel.highlight.unwrap_or(0) as isize;
        let next = (current + step).clamp(0, len as isize - 1) as usize;
        panel.highlight = Some(next);
        self.ensure_tab_panel_highlight_visible(viewport_h);
        cx.notify();
    }

    fn sync_tab_panel_after_close(&mut self, viewport_h: f32) {
        self.ensure_tab_panel_highlight_visible(viewport_h);
    }

    pub(crate) fn close_tab_from_panel(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix >= self.tabs.len() {
            return;
        }
        let viewport_h = f32::from(window.viewport_size().height);
        self.close_tab(ix, window, cx);
        if self.tab_panel.is_some() {
            self.sync_tab_panel_after_close(viewport_h);
            cx.notify();
        }
    }

    pub(crate) fn handle_tab_panel_key(
        &mut self,
        ks: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_panel.is_none() {
            return;
        }
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        let viewport_h = f32::from(window.viewport_size().height);
        if mods.control {
            match key {
                "a" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    *selection = if text.is_empty() {
                        None
                    } else {
                        Some((0, text.len()))
                    };
                    *cursor = text.len();
                }),
                "c" | "x" => {
                    let selected = self.tab_panel.as_ref().and_then(|panel| {
                        let range = text_selected_range(&panel.query, panel.selection);
                        range
                            .map(|(start, end)| panel.query[start..end].to_string())
                            .or_else(|| Some(panel.query.clone()))
                    });
                    if let Some(text) = selected.filter(|text| !text.is_empty()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x" {
                            self.edit_tab_panel_text(cx, |text, cursor, selection| {
                                text_delete_selection(text, cursor, selection);
                            });
                        }
                    }
                    cx.notify();
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.replace(['\n', '\r'], " ");
                        self.edit_tab_panel_text(cx, |query, cursor, selection| {
                            text_insert(query, cursor, selection, &text);
                        });
                    } else {
                        cx.notify();
                    }
                }
                "w" => {
                    let filtered = self.filtered_tab_indices();
                    let ix = self
                        .tab_panel
                        .as_ref()
                        .and_then(|panel| panel.highlight)
                        .and_then(|pos| filtered.get(pos).copied())
                        .or_else(|| filtered.first().copied());
                    if let Some(ix) = ix {
                        self.close_tab_from_panel(ix, window, cx);
                    } else {
                        self.close_tab_panel(cx);
                    }
                }
                "left" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, true, mods.shift);
                }),
                "right" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, false, mods.shift);
                }),
                "home" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    text_move_home(text, cursor, selection, mods.shift);
                }),
                "end" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    text_move_end(text, cursor, selection, mods.shift);
                }),
                "backspace" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    text_delete_word_back(text, cursor, selection);
                }),
                "delete" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                    text_delete_word_forward(text, cursor, selection);
                }),
                _ => {
                    cx.notify();
                }
            }
            return;
        }
        match key {
            "escape" => self.close_tab_panel(cx),
            "enter" => {
                let filtered = self.filtered_tab_indices();
                if !filtered.is_empty() {
                    let pos = self
                        .tab_panel
                        .as_ref()
                        .and_then(|panel| panel.highlight)
                        .unwrap_or(0)
                        .min(filtered.len() - 1);
                    let ix = filtered[pos];
                    self.select_tab(ix, cx);
                }
            }
            "up" | "down" => {
                let step = if key == "down" { 1 } else { -1 };
                self.move_tab_panel_highlight(step, viewport_h, cx);
            }
            "pageup" | "pagedown" => {
                let len = self.filtered_tab_indices().len();
                let list_h = tab_panel_list_height(len, viewport_h);
                let rows = (list_h / TAB_PANEL_ROW_H).floor().max(1.0) as isize;
                let step = if key == "pagedown" { rows } else { -rows };
                self.move_tab_panel_highlight(step, viewport_h, cx);
            }
            "left" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                text_move_left(text, cursor, selection, mods.shift);
            }),
            "right" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                text_move_right(text, cursor, selection, mods.shift);
            }),
            "home" => {
                if self
                    .tab_panel
                    .as_ref()
                    .is_some_and(|panel| panel.query.is_empty())
                {
                    let len = self.filtered_tab_indices().len();
                    self.move_tab_panel_highlight(-(len as isize), viewport_h, cx);
                } else {
                    self.edit_tab_panel_text(cx, |text, cursor, selection| {
                        text_move_home(text, cursor, selection, mods.shift);
                    });
                }
            }
            "end" => {
                if self
                    .tab_panel
                    .as_ref()
                    .is_some_and(|panel| panel.query.is_empty())
                {
                    let len = self.filtered_tab_indices().len();
                    self.move_tab_panel_highlight(len as isize, viewport_h, cx);
                } else {
                    self.edit_tab_panel_text(cx, |text, cursor, selection| {
                        text_move_end(text, cursor, selection, mods.shift);
                    });
                }
            }
            "backspace" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                text_backspace(text, cursor, selection);
            }),
            "delete" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                text_delete_forward(text, cursor, selection);
            }),
            "space" => self.edit_tab_panel_text(cx, |text, cursor, selection| {
                text_insert(text, cursor, selection, " ");
            }),
            "tab" => {}
            _ => {
                if let Some(ch) = Self::text_char(ks) {
                    self.edit_tab_panel_text(cx, |text, cursor, selection| {
                        text_insert(text, cursor, selection, ch);
                    });
                } else {
                    cx.notify();
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn open_tab_menu(&mut self, anchor: MenuAnchor, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.tab_panel = None;
        let current = self.tab().path.clone();
        let items = vec![
            menu_item(
                "Nueva pestaña",
                Some("add"),
                Some("Ctrl+T"),
                MenuAction::NewTab,
                true,
                false,
                false,
            ),
            menu_item(
                "Cerrar pestaña",
                Some("dismiss"),
                Some("Ctrl+W"),
                MenuAction::CloseTab,
                true,
                false,
                false,
            ),
            menu_item(
                "Cerrar las demás pestañas",
                Some("dismiss"),
                None,
                MenuAction::CloseOtherTabs,
                self.tabs.len() > 1,
                false,
                false,
            ),
            menu_item(
                "Cerrar pestañas a la derecha",
                Some("dismiss"),
                None,
                MenuAction::CloseTabsRight,
                self.active + 1 < self.tabs.len(),
                false,
                false,
            ),
            menu_item(
                "Duplicar pestaña",
                Some("square_multiple"),
                None,
                MenuAction::DuplicateTab,
                true,
                false,
                true,
            ),
            menu_item(
                "Abrir en una ventana nueva",
                Some("square_multiple"),
                None,
                MenuAction::OpenInNewWindow(current),
                true,
                false,
                false,
            ),
        ];
        self.push_root_menu(anchor_fallback(anchor), items, Some(anchor));
        cx.notify();
    }

    pub(crate) fn open_terminal_at(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.in_trash() || path.starts_with(places::trash_dir()) {
            self.trash_blocked(cx);
            return;
        }
        self.finish_rename(cx);
        self.menus.clear();
        let dir = if path.is_dir() {
            path
        } else {
            path.parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(places::home_dir)
        };
        match ops::open_terminal(&dir) {
            Ok(()) => self.status = None,
            Err(error) => self.status = Some(format!("Error: {error}")),
        }
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn mount_place(&mut self, place_ix: usize, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        let Some(place) = self.places.get(place_ix).cloned() else {
            return;
        };
        if place.mounted && place.path.is_dir() {
            self.navigate_to(place.path, cx);
            return;
        }
        let target = place
            .activation_root
            .clone()
            .or_else(|| place.device.clone())
            .unwrap_or_default();
        self.mount_target(target, cx);
    }

    fn mount_target(&mut self, target: String, cx: &mut Context<Self>) {
        if target.is_empty() {
            self.status = Some("Error: no se pudo montar la unidad".into());
            cx.notify();
            return;
        }
        self.status = Some("Montando…".into());
        cx.notify();
        let target_bg = target.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { places::mount(&target_bg) })
                .await;
            this.update(cx, |app, cx| match result {
                Ok(path) => {
                    app.status = None;
                    app.navigate_to(path, cx);
                    app.refresh_places_async(cx);
                }
                Err(_) => {
                    places::invalidate_gio_cache();
                    app.rebuild_places();
                    let mounted_path = app
                        .places
                        .iter()
                        .find(|place| {
                            place.mounted
                                && (place.activation_root.as_deref() == Some(target.as_str())
                                    || place.device.as_deref() == Some(target.as_str()))
                        })
                        .map(|place| place.path.clone());
                    match mounted_path {
                        Some(path) => {
                            app.status = None;
                            app.navigate_to(path, cx);
                        }
                        None => {
                            app.status = Some("Error: no se pudo montar la unidad".into());
                            cx.notify();
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn unmount_place(&mut self, path: PathBuf, eject: bool, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        self.menus.clear();
        self.status = Some(
            if eject {
                "Expulsando…"
            } else {
                "Desmontando…"
            }
            .into(),
        );
        cx.notify();
        let target = path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if eject {
                        places::eject(&target)
                    } else {
                        places::unmount(&target)
                    }
                })
                .await;
            this.update(cx, |app, cx| {
                app.status = result_status(result);
                places::invalidate_gio_cache();
                app.rebuild_places();
                if app.tab().path.starts_with(&path) {
                    app.navigate_to(places::home_dir(), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn push_undo(&mut self, action: UndoAction) {
        self.redo_stack.clear();
        self.push_undo_raw(action);
    }

    fn push_undo_raw(&mut self, action: UndoAction) {
        const MAX_UNDO: usize = 20;
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(action);
    }

    fn push_redo(&mut self, action: UndoAction) {
        const MAX_UNDO: usize = 20;
        if self.redo_stack.len() >= MAX_UNDO {
            self.redo_stack.remove(0);
        }
        self.redo_stack.push(action);
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let Some(action) = self.undo_stack.pop() else {
            self.status = Some("No hay nada que deshacer".into());
            cx.notify();
            return;
        };
        self.status = Some("Deshaciendo…".into());
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { execute_undo(action) })
                .await;
            this.update(cx, |app, cx| {
                let status = errors_status(&outcome.errors);
                if let Some(redo) = outcome.redo_action {
                    app.push_redo(redo);
                }
                if let Some(retry) = outcome.retry_undo {
                    app.push_undo_raw(retry);
                }
                if let Some(dir) = outcome.target_dir.clone() {
                    let pending: HashSet<PathBuf> = outcome.restored.iter().cloned().collect();
                    if app.tab().path != dir {
                        if pending.is_empty() {
                            app.navigate_to(dir, cx);
                        } else {
                            app.navigate_to_selection(dir, pending, cx);
                        }
                        if status.is_some() {
                            app.status = status;
                        }
                    } else {
                        app.status = status;
                        if !pending.is_empty() {
                            app.tab_mut().pending_select = Some(pending);
                        }
                        let active = app.active;
                        app.load_tab_force(active, cx);
                    }
                } else {
                    app.status = status;
                    let active = app.active;
                    app.load_tab_force(active, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let Some(action) = self.redo_stack.pop() else {
            self.status = Some("No hay nada que rehacer".into());
            cx.notify();
            return;
        };
        self.status = Some("Rehaciendo…".into());
        self.menus.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (outcome, updated) = cx
                .background_spawn(async move { execute_redo(action) })
                .await;
            this.update(cx, |app, cx| {
                let status = errors_status(&outcome.errors);
                if let Some(action) = updated {
                    app.push_undo_raw(action);
                }
                if let Some(dir) = outcome.target_dir.clone() {
                    let pending: HashSet<PathBuf> = outcome.restored.iter().cloned().collect();
                    if app.tab().path != dir {
                        if pending.is_empty() {
                            app.navigate_to(dir, cx);
                        } else {
                            app.navigate_to_selection(dir, pending, cx);
                        }
                        if status.is_some() {
                            app.status = status;
                        }
                    } else {
                        app.status = status;
                        if !pending.is_empty() {
                            app.tab_mut().pending_select = Some(pending);
                        }
                        let active = app.active;
                        app.load_tab_force(active, cx);
                    }
                } else {
                    app.status = status;
                    let active = app.active;
                    app.load_tab_force(active, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    #[allow(dead_code)]
    pub fn status_summary(&self) -> StatusSummary {
        let tab = self.tab();
        let counts = compute_status_counts(&tab.entries, &tab.visible, &tab.selected);
        let total = tab.visible.len();
        let selected = counts.selected_count;
        let selected_bytes = counts.selected_bytes;
        let text = if tab.searching || !tab.filter.trim().is_empty() {
            if tab.search_loading {
                "Buscando…".to_string()
            } else if tab.search_truncated {
                if total == 1 {
                    "1 archivo encontrado (búsqueda truncada)".to_string()
                } else {
                    format!("{total} archivos encontrados (búsqueda truncada)")
                }
            } else if total == 1 {
                "1 archivo encontrado".to_string()
            } else {
                format!("{total} archivos encontrados")
            }
        } else if selected == 0 {
            format!(
                "{total} {}",
                if total == 1 { "elemento" } else { "elementos" }
            )
        } else if selected == 1 {
            "1 elemento seleccionado".to_string()
        } else {
            format!("{selected} elementos seleccionados")
        };
        StatusSummary {
            total,
            folders: counts.folders,
            files: counts.files,
            total_bytes: counts.total_bytes,
            free_bytes: self.cached_free_bytes(&tab.path),
            selected,
            selected_count: selected,
            selected_bytes,
            selected_folders: counts.selected_folders,
            selected_files: counts.selected_files,
            selected_name: counts.selected_name,
            selected_size: counts.selected_size,
            selected_kind: counts.selected_kind,
            selected_is_dir: counts.selected_is_dir,
            searching: tab.searching,
            search_loading: tab.search_loading,
            truncated: tab.search_truncated,
            text,
        }
    }

    fn cached_free_bytes(&self, path: &Path) -> Option<u64> {
        let now = Instant::now();
        if let Ok(cache) = self.free_space_cache.try_borrow()
            && let Some((at, value)) = cache.get(path)
            && now.duration_since(*at) < Duration::from_secs(5)
        {
            return *value;
        }
        let value = places::free_space(path).map(|(free, _)| free);
        if let Ok(mut cache) = self.free_space_cache.try_borrow_mut() {
            if cache.len() > 32 {
                cache.clear();
            }
            cache.insert(path.to_path_buf(), (now, value));
        }
        value
    }

    pub(crate) fn perform_action(
        &mut self,
        action: MenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menus.clear();
        match action {
            MenuAction::Open(path) => self.open_path(&path, cx),
            MenuAction::OpenHistory(ix) => self.go_history_index(ix, cx),
            MenuAction::OpenWith(path) => self.open_with_dialog(path, cx),
            MenuAction::OpenInNewTab(path) => self.open_in_new_tab(path, cx),
            MenuAction::OpenInNewWindow(path) => self.open_in_new_window(path, cx),
            MenuAction::OpenTerminal(path) => self.open_terminal_at(path, cx),
            MenuAction::Cut => self.copy_selection(true, cx),
            MenuAction::Copy => self.copy_selection(false, cx),
            MenuAction::Paste => self.paste(cx),
            MenuAction::Rename => self.begin_rename(cx),
            MenuAction::BulkRename => self.open_bulk_rename(cx),
            MenuAction::Share => self.share_selection(cx),
            MenuAction::Delete => self.delete_selection(cx),
            MenuAction::DeletePermanent => self.request_delete_permanent(cx),
            MenuAction::RestoreFromTrash => self.restore_selection(cx),
            MenuAction::NewFolder => self.new_folder(cx),
            MenuAction::NewFile => self.new_file(cx),
            MenuAction::NewFromTemplate(template) => self.new_from_template(template, cx),
            MenuAction::NewCsv => self.new_csv_file(cx),
            MenuAction::NewMarkdown => self.new_markdown_file(cx),
            MenuAction::NewJson => self.new_json_file(cx),
            MenuAction::NewZip => self.new_zip_file(cx),
            MenuAction::NewShortcut => self.new_shortcut(cx),
            MenuAction::Compress => self.compress_selection(cx),
            MenuAction::Compress7z => self.compress_selection_7z(cx),
            MenuAction::CompressTar => self.compress_selection_tar(cx),
            MenuAction::CompressTarGz => self.compress_selection_tar_gz(cx),
            MenuAction::Extract(path) => self.extract_selection(path, false, cx),
            MenuAction::ExtractHere(path) => self.extract_selection(path, true, cx),
            MenuAction::Execute(path) => {
                self.finish_rename(cx);
                self.execute_path(&path, cx);
            }
            MenuAction::RunUca {
                action,
                files,
                working_dir,
            } => self.run_uca_action(&action, &files, &working_dir, cx),
            MenuAction::Properties(path) => self.open_properties(path, cx),
            MenuAction::PropertiesSelection => self.open_properties_for_selection(cx),
            MenuAction::SelectAll => self.select_all(cx),
            MenuAction::SelectNone => self.select_none(cx),
            MenuAction::InvertSelection => self.invert_selection(cx),
            MenuAction::SelectByPattern => self.open_select_pattern(cx),
            MenuAction::Refresh => {
                self.finish_rename(cx);
                self.refresh_all(cx);
            }
            MenuAction::ToggleHidden => self.toggle_hidden(cx),
            MenuAction::ToggleExtensions => self.toggle_extensions(cx),
            MenuAction::ToggleFoldersFirst => self.toggle_folders_first(cx),
            MenuAction::ToggleDetailsPane => self.toggle_details_pane(cx),
            MenuAction::TogglePreviewPane => self.toggle_preview_pane(cx),
            MenuAction::EmptyTrash => self.request_empty_trash(cx),
            MenuAction::SetSort(key, asc) => self.set_sort(key, asc, cx),
            MenuAction::SetView(mode) => self.set_view_mode(mode, cx),
            MenuAction::ZoomIn => self.zoom_action(ZoomAction::In, cx),
            MenuAction::ZoomOut => self.zoom_action(ZoomAction::Out, cx),
            MenuAction::ZoomReset => self.zoom_action(ZoomAction::Reset, cx),
            MenuAction::SetSearchScope(scope) => self.set_search_scope(scope, cx),
            MenuAction::ClearSearch => {
                self.clear_search(cx);
                self.search_active = false;
                self.search_selection = None;
            }
            MenuAction::Undo => self.undo(cx),
            MenuAction::Redo => self.redo(cx),
            MenuAction::Unmount(path) => self.unmount_place(path, false, cx),
            MenuAction::Eject(path) => self.unmount_place(path, true, cx),
            MenuAction::Mount(target) => self.mount_target(target, cx),
            MenuAction::CopyPath(path) => {
                let text = if path.starts_with(places::trash_dir()) {
                    ops::trash_original_path(&path)
                        .map(|original| original.display().to_string())
                        .unwrap_or_else(|| path.display().to_string())
                } else {
                    path.display().to_string()
                };
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.status = None;
                self.menus.clear();
                cx.notify();
            }
            MenuAction::CopyPathSelection => self.copy_path(cx),
            MenuAction::PinToHome(path) => self.pin_to_home(path, cx),
            MenuAction::UnpinFromHome(path) => self.unpin_from_home(path, cx),
            MenuAction::AddFavorite(path) => self.add_favorite(path, cx),
            MenuAction::RemoveFavorite(path) => self.remove_favorite(path, cx),
            MenuAction::NewTab => self.new_tab(cx),
            MenuAction::CloseTab => {
                let active = self.active;
                self.close_tab(active, window, cx);
            }
            MenuAction::DuplicateTab => {
                let active = self.active;
                self.duplicate_tab(active, cx);
            }
            MenuAction::CloseOtherTabs => {
                let active = self.active;
                self.close_other_tabs(active, cx);
            }
            MenuAction::CloseTabsRight => {
                let active = self.active;
                self.close_tabs_right(active, cx);
            }
            MenuAction::ReopenClosedTab => self.reopen_closed_tab(cx),
            MenuAction::OpenSettings => self.open_settings(cx),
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

    fn handle_rename_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        if mods.control {
            match key {
                "a" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.select_all();
                    }
                }
                "c" | "x" => {
                    let selected = self.rename.as_ref().and_then(|rename| {
                        rename
                            .selected_range()
                            .map(|(start, end)| rename.text[start..end].to_string())
                            .or_else(|| Some(rename.text.clone()))
                    });
                    if let Some(text) = selected {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x"
                            && let Some(rename) = self.rename.as_mut()
                        {
                            rename.delete_selection();
                        }
                    }
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.replace(['\n', '\r'], " ");
                        if let Some(rename) = self.rename.as_mut() {
                            rename.insert(&text);
                        }
                    }
                }
                "backspace" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.delete_word_back();
                    }
                }
                "delete" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.delete_word_forward();
                    }
                }
                "left" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.move_word_left(mods.shift);
                    }
                }
                "right" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.move_word_right(mods.shift);
                    }
                }
                "home" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.move_home(mods.shift);
                    }
                }
                "end" => {
                    if let Some(rename) = self.rename.as_mut() {
                        rename.move_end(mods.shift);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        let mut commit = false;
        let mut cancel = false;
        if let Some(rename) = self.rename.as_mut() {
            match key {
                "enter" => commit = true,
                "escape" => cancel = true,
                "backspace" => rename.backspace(),
                "delete" => rename.delete_forward(),
                "left" => rename.move_left(mods.shift),
                "right" => rename.move_right(mods.shift),
                "home" => rename.move_home(mods.shift),
                "end" => rename.move_end(mods.shift),
                "space" => rename.insert(" "),
                _ => {
                    if let Some(ch) = Self::text_char(ks) {
                        rename.insert(ch);
                    }
                }
            }
        }
        if commit {
            self.finish_rename(cx);
        }
        if cancel {
            self.rename = None;
            self.flush_pending_dir_refresh(cx);
        }
        cx.notify();
    }

    fn handle_path_edit_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        if mods.control {
            match key {
                "a" => {
                    if let Some(edit) = self.path_edit.as_mut() {
                        edit.select_all();
                        edit.completion = None;
                    }
                    self.path_edit_fresh = false;
                }
                "c" | "x" => {
                    let selected = self.path_edit.as_ref().and_then(|edit| {
                        edit.selected_range()
                            .map(|(start, end)| edit.text[start..end].to_string())
                            .or_else(|| Some(edit.text.clone()))
                    });
                    if let Some(text) = selected {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x"
                            && let Some(edit) = self.path_edit.as_mut()
                        {
                            edit.delete_selection();
                            edit.completion = None;
                            self.path_edit_fresh = false;
                        }
                    }
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.replace(['\n', '\r'], "");
                        if self.path_edit_fresh
                            && let Some(edit) = self.path_edit.as_mut()
                        {
                            edit.text.clear();
                            edit.cursor = 0;
                            edit.selection = None;
                            edit.completion = None;
                            self.path_edit_fresh = false;
                        }
                        if let Some(edit) = self.path_edit.as_mut() {
                            edit.insert(&text);
                        }
                        self.refresh_path_completion(true, cx);
                    }
                }
                "left" | "right" => {
                    if let Some(edit) = self.path_edit.as_mut() {
                        if key == "left" {
                            edit.move_word_left(mods.shift);
                        } else {
                            edit.move_word_right(mods.shift);
                        }
                        edit.completion = None;
                    }
                    self.path_edit_fresh = false;
                }
                "home" | "end" => {
                    if let Some(edit) = self.path_edit.as_mut() {
                        if key == "home" {
                            edit.move_home(mods.shift);
                        } else {
                            edit.move_end(mods.shift);
                        }
                        edit.completion = None;
                    }
                    self.path_edit_fresh = false;
                }
                "backspace" => {
                    if self.path_edit_fresh {
                        if let Some(edit) = self.path_edit.as_mut() {
                            edit.text.clear();
                            edit.cursor = 0;
                            edit.selection = None;
                            edit.completion = None;
                        }
                        self.path_edit_fresh = false;
                    } else if let Some(edit) = self.path_edit.as_mut() {
                        edit.delete_word_back();
                        edit.completion = None;
                    }
                }
                "delete" => {
                    if self.path_edit_fresh {
                        if let Some(edit) = self.path_edit.as_mut() {
                            edit.text.clear();
                            edit.cursor = 0;
                            edit.selection = None;
                            edit.completion = None;
                        }
                        self.path_edit_fresh = false;
                    } else if let Some(edit) = self.path_edit.as_mut() {
                        edit.delete_word_forward();
                        edit.completion = None;
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        let fresh = self.path_edit_fresh;
        match key {
            "enter" => {
                self.path_completion_confirm(cx);
                cx.notify();
                return;
            }
            "escape" => {
                if self.path_completion_escape(cx) {
                    return;
                }
                self.cancel_path_edit(cx);
                return;
            }
            "tab" => {
                self.path_completion_tab(cx);
                cx.notify();
                return;
            }
            "up" | "down" => {
                let step = if key == "down" { 1 } else { -1 };
                self.path_completion_move(step, cx);
                cx.notify();
                return;
            }
            "backspace" | "delete" | "space" => {
                if fresh {
                    if let Some(edit) = self.path_edit.as_mut() {
                        edit.text.clear();
                        edit.cursor = 0;
                        edit.selection = None;
                        edit.completion = None;
                    }
                    self.path_edit_fresh = false;
                    if key == "space"
                        && let Some(edit) = self.path_edit.as_mut()
                    {
                        edit.insert(" ");
                    }
                    if key == "space" {
                        self.refresh_path_completion(true, cx);
                    }
                } else {
                    if let Some(edit) = self.path_edit.as_mut() {
                        match key {
                            "backspace" => edit.backspace(),
                            "delete" => edit.delete_forward(),
                            "space" => edit.insert(" "),
                            _ => {}
                        }
                        if key != "space" {
                            edit.completion = None;
                        }
                    }
                    if key == "space" {
                        self.refresh_path_completion(true, cx);
                    }
                }
            }
            "left" | "right" | "home" | "end" => {
                if let Some(edit) = self.path_edit.as_mut() {
                    match key {
                        "left" => edit.move_left(mods.shift),
                        "right" => edit.move_right(mods.shift),
                        "home" => edit.move_home(mods.shift),
                        _ => edit.move_end(mods.shift),
                    }
                    edit.completion = None;
                }
                self.path_edit_fresh = false;
            }
            _ => {
                if let Some(ch) = Self::text_char(ks) {
                    if fresh {
                        if let Some(edit) = self.path_edit.as_mut() {
                            edit.text.clear();
                            edit.cursor = 0;
                            edit.selection = None;
                            edit.completion = None;
                        }
                        self.path_edit_fresh = false;
                    }
                    if let Some(edit) = self.path_edit.as_mut() {
                        edit.insert(ch);
                    }
                    self.refresh_path_completion(true, cx);
                }
            }
        }
        cx.notify();
    }

    fn edit_search_text(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut String, &mut usize, &mut Option<(usize, usize)>),
    ) {
        let mut text = self.tab().filter.clone();
        let mut cursor = self.search_cursor.min(text.len());
        while !text.is_char_boundary(cursor) {
            cursor -= 1;
        }
        let mut selection = self.search_selection.and_then(|(start, end)| {
            let start = start.min(text.len());
            let end = end.min(text.len());
            if start < end {
                Some((start, end))
            } else {
                None
            }
        });
        edit(&mut text, &mut cursor, &mut selection);
        self.search_cursor = cursor;
        self.search_selection = selection;
        if text != self.tab().filter {
            self.set_search_query(text, cx);
        } else {
            cx.notify();
        }
    }

    fn handle_search_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        let key = ks.key.as_str();
        let mods = ks.modifiers;
        if mods.control {
            match key {
                "a" => self.edit_search_text(cx, |text, cursor, selection| {
                    *selection = if text.is_empty() {
                        None
                    } else {
                        Some((0, text.len()))
                    };
                    *cursor = text.len();
                }),
                "c" | "x" => {
                    let selected = {
                        let tab = self.tab();
                        let range = text_selected_range(&tab.filter, self.search_selection);
                        range
                            .map(|(start, end)| tab.filter[start..end].to_string())
                            .or_else(|| Some(tab.filter.clone()))
                    };
                    if let Some(text) = selected.filter(|text| !text.is_empty()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x" {
                            self.edit_search_text(cx, |text, cursor, selection| {
                                text_delete_selection(text, cursor, selection);
                            });
                        }
                    }
                    cx.notify();
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.replace(['\n', '\r'], " ");
                        self.edit_search_text(cx, |query, cursor, selection| {
                            text_insert(query, cursor, selection, &text);
                        });
                    } else {
                        cx.notify();
                    }
                }
                "left" => self.edit_search_text(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, true, mods.shift);
                }),
                "right" => self.edit_search_text(cx, |text, cursor, selection| {
                    text_move_word(text, cursor, selection, false, mods.shift);
                }),
                "home" => self.edit_search_text(cx, |text, cursor, selection| {
                    text_move_home(text, cursor, selection, mods.shift);
                }),
                "end" => self.edit_search_text(cx, |text, cursor, selection| {
                    text_move_end(text, cursor, selection, mods.shift);
                }),
                "backspace" => self.edit_search_text(cx, |text, cursor, selection| {
                    text_delete_word_back(text, cursor, selection);
                }),
                "delete" => self.edit_search_text(cx, |text, cursor, selection| {
                    text_delete_word_forward(text, cursor, selection);
                }),
                _ => {
                    cx.notify();
                }
            }
            return;
        }
        match key {
            "escape" => {
                if !self.tab().filter.is_empty() {
                    self.search_cursor = 0;
                    self.search_selection = None;
                    self.clear_search(cx);
                    self.search_active = true;
                } else {
                    self.search_active = false;
                    self.search_selection = None;
                }
            }
            "enter" => {
                let has_query = !self.tab().filter.trim().is_empty();
                let has_target = !self.tab().selected.is_empty() || self.tab().focus.is_some();
                let has_results = !self.tab().visible.is_empty();
                if has_target || (has_query && has_results) {
                    if !has_target {
                        let tab = self.tab_mut();
                        apply_selection_move(tab, 0, false);
                        scroll_to_index(tab, 0);
                    }
                    self.search_active = false;
                    self.search_selection = None;
                    self.open_selected(cx);
                }
            }
            "down" => {
                self.search_active = false;
                self.search_selection = None;
                self.move_selection(1, mods.shift, cx);
            }
            "up" => {
                self.search_active = false;
                self.search_selection = None;
                self.move_selection(-1, mods.shift, cx);
            }
            "left" => self.edit_search_text(cx, |text, cursor, selection| {
                text_move_left(text, cursor, selection, mods.shift);
            }),
            "right" => self.edit_search_text(cx, |text, cursor, selection| {
                text_move_right(text, cursor, selection, mods.shift);
            }),
            "home" => self.edit_search_text(cx, |text, cursor, selection| {
                text_move_home(text, cursor, selection, mods.shift);
            }),
            "end" => self.edit_search_text(cx, |text, cursor, selection| {
                text_move_end(text, cursor, selection, mods.shift);
            }),
            "backspace" => self.edit_search_text(cx, |text, cursor, selection| {
                text_backspace(text, cursor, selection);
            }),
            "delete" => self.edit_search_text(cx, |text, cursor, selection| {
                text_delete_forward(text, cursor, selection);
            }),
            "space" => self.edit_search_text(cx, |text, cursor, selection| {
                text_insert(text, cursor, selection, " ");
            }),
            _ => {
                if let Some(ch) = Self::text_char(ks) {
                    self.edit_search_text(cx, |text, cursor, selection| {
                        text_insert(text, cursor, selection, ch);
                    });
                } else {
                    cx.notify();
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = ks.modifiers;

        if !self.menus.is_empty() {
            match key {
                "escape" => {
                    if self.menus.len() > 1 {
                        self.menus.pop();
                    } else {
                        self.menus.clear();
                    }
                }
                "down" | "up" => {
                    let step: isize = if key == "down" { 1 } else { -1 };
                    move_menu_highlight(&mut self.menus, step);
                }
                "right" => {
                    if self.menus.len() == 1
                        && let Some(ix) = self.menus.first().and_then(|menu| menu.highlight)
                    {
                        let anchor = menu_keyboard_anchor(&self.menus, ix);
                        self.open_submenu(ix, anchor, cx);
                    }
                }
                "left" => {
                    if self.menus.len() > 1 {
                        self.menus.pop();
                    }
                }
                "enter" => {
                    let target = self.menus.last().and_then(|menu| {
                        let ix = menu.highlight?;
                        let item = menu.items.get(ix)?;
                        if item.enabled {
                            Some((ix, item.submenu.is_some(), item.action.clone()))
                        } else {
                            None
                        }
                    });
                    if let Some((ix, has_submenu, action)) = target {
                        if has_submenu && self.menus.len() == 1 {
                            let anchor = menu_keyboard_anchor(&self.menus, ix);
                            self.open_submenu(ix, anchor, cx);
                        } else {
                            self.menus.clear();
                            self.perform_action(action, window, cx);
                        }
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        if self.bulk_rename.is_some() {
            self.handle_bulk_rename_key(ks, cx);
            return;
        }

        if self.pattern_dialog.is_some() {
            self.handle_pattern_dialog_key(ks, cx);
            return;
        }

        if self.settings_open {
            if key == "escape" || (mods.control && key == ",") {
                self.close_settings(cx);
            }
            return;
        }

        if self.open_with.is_some() {
            if key == "escape" {
                self.open_with = None;
                cx.notify();
            } else if key == "enter" {
                let app_id = self.open_with.as_ref().and_then(|state| {
                    state
                        .apps
                        .iter()
                        .find(|app| app.is_default)
                        .or_else(|| state.apps.first())
                        .map(|app| app.id.clone())
                });
                if let Some(app_id) = app_id {
                    self.choose_open_with(&app_id, cx);
                } else {
                    self.open_with = None;
                    cx.notify();
                }
            }
            return;
        }

        if self.properties.is_some() {
            if key == "escape" {
                self.properties = None;
                cx.notify();
            } else if key == "enter" {
                self.apply_properties(true, cx);
            }
            return;
        }

        if self.confirm.is_some() {
            if key == "escape" {
                self.cancel_confirm(cx);
            } else if key == "enter" {
                self.confirm_action(cx);
            }
            return;
        }

        if self.conflict.is_some() {
            if key == "escape" {
                self.cancel_conflict(cx);
            }
            return;
        }

        if self.rename.is_none()
            && self.path_edit.is_none()
            && !self.search_active
            && self.tab_panel.is_none()
            && self.handle_picker_filename_key(ks, cx)
        {
            return;
        }

        let text_mode = self.rename.is_some() || self.path_edit.is_some() || self.search_active;
        let panel_mode = self.tab_panel.is_some();
        if mods.control && !mods.alt && (text_mode || panel_mode) {
            let viewport_h = f32::from(window.viewport_size().height);
            let handled = match key {
                "t" if mods.shift => {
                    self.dismiss_transient_modes(cx);
                    self.reopen_closed_tab(cx);
                    true
                }
                "t" => {
                    self.dismiss_transient_modes(cx);
                    self.new_tab(cx);
                    true
                }
                "w" if text_mode => {
                    self.dismiss_transient_modes(cx);
                    let active = self.active;
                    self.close_tab(active, window, cx);
                    true
                }
                "tab" => {
                    self.dismiss_transient_modes(cx);
                    if mods.shift {
                        self.prev_tab(cx);
                    } else {
                        self.next_tab(cx);
                    }
                    true
                }
                "a" if mods.shift => {
                    self.dismiss_transient_modes(cx);
                    self.toggle_tab_panel(viewport_h, cx);
                    true
                }
                "n" if mods.shift => {
                    self.dismiss_transient_modes(cx);
                    self.new_folder(cx);
                    true
                }
                "l" => {
                    self.dismiss_transient_modes(cx);
                    self.begin_path_edit(cx);
                    true
                }
                "f" | "e" => {
                    self.dismiss_transient_modes(cx);
                    self.begin_search(cx);
                    true
                }
                "h" => {
                    self.dismiss_transient_modes(cx);
                    self.toggle_hidden(cx);
                    true
                }
                "i" if mods.shift => {
                    self.dismiss_transient_modes(cx);
                    self.invert_selection(cx);
                    true
                }
                "," => {
                    self.dismiss_transient_modes(cx);
                    self.open_settings(cx);
                    true
                }
                "r" => {
                    self.dismiss_transient_modes(cx);
                    self.reload_active(cx);
                    true
                }
                _ => false,
            };
            if handled {
                cx.notify();
                return;
            }
        }

        if self.rename.is_some() {
            self.handle_rename_key(ks, cx);
            return;
        }

        if self.path_edit.is_some() {
            self.handle_path_edit_key(ks, cx);
            return;
        }

        if self.search_active {
            self.handle_search_key(ks, cx);
            return;
        }

        if self.tab_panel.is_some() {
            self.handle_tab_panel_key(ks, window, cx);
            return;
        }

        if mods.control {
            match key {
                "a" if mods.shift => {
                    self.toggle_tab_panel(f32::from(window.viewport_size().height), cx)
                }
                "c" if mods.shift => self.copy_path(cx),
                "n" if mods.shift => self.new_folder(cx),
                "t" if mods.shift => self.reopen_closed_tab(cx),
                "z" if mods.shift => self.redo(cx),
                "y" => self.redo(cx),
                "d" => self.delete_selection(cx),
                "c" => self.copy_selection(false, cx),
                "x" => self.copy_selection(true, cx),
                "v" => self.paste(cx),
                "a" => self.select_all(cx),
                "z" => self.undo(cx),
                "l" => self.begin_path_edit(cx),
                "h" => self.toggle_hidden(cx),
                "i" if mods.shift => self.invert_selection(cx),
                "," => {
                    if self.settings_open {
                        self.close_settings(cx);
                    } else {
                        self.open_settings(cx);
                    }
                }
                "f" | "e" => self.begin_search(cx),
                "s" => self.open_select_pattern(cx),
                "r" if mods.shift => self.open_bulk_rename(cx),
                "=" | "+" | "plus" | "add" => self.zoom_action(ZoomAction::In, cx),
                "-" | "_" | "minus" | "subtract" => self.zoom_action(ZoomAction::Out, cx),
                "0" => self.zoom_action(ZoomAction::Reset, cx),
                "n" => {
                    let current = self.tab().path.clone();
                    self.open_in_new_window(current, cx);
                }
                "t" => self.new_tab(cx),
                "w" => {
                    let active = self.active;
                    self.close_tab(active, window, cx);
                }
                "r" => {
                    self.finish_rename(cx);
                    self.reload_active(cx);
                }
                "home" => self.select_edge(true, mods.shift, cx),
                "end" => self.select_edge(false, mods.shift, cx),
                "tab" => {
                    if mods.shift {
                        self.prev_tab(cx);
                    } else {
                        self.next_tab(cx);
                    }
                }
                "pageup" => self.prev_tab(cx),
                "pagedown" => self.next_tab(cx),
                "!" | "@" | "#" | "$" | "%" | "^" | "&" | "*" | "(" => {
                    let mode = match key {
                        "!" => ViewMode::LargeIcons,
                        "@" => ViewMode::MediumIcons,
                        "#" => ViewMode::SmallIcons,
                        "$" => ViewMode::List,
                        _ => ViewMode::Details,
                    };
                    self.set_view_mode(mode, cx);
                }
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                    if mods.shift {
                        let mode = match key {
                            "1" => ViewMode::LargeIcons,
                            "2" => ViewMode::MediumIcons,
                            "3" => ViewMode::SmallIcons,
                            "4" => ViewMode::List,
                            _ => ViewMode::Details,
                        };
                        self.set_view_mode(mode, cx);
                    } else {
                        let number = key.parse::<usize>().unwrap_or(1);
                        self.select_tab_number(number, cx);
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
                "d" => self.begin_path_edit(cx),
                "home" => self.navigate_to(places::home_dir(), cx),
                "enter" => self.open_properties_for_selection(cx),
                "p" if mods.shift => self.toggle_details_pane(cx),
                "p" => self.toggle_preview_pane(cx),
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "0" => {
                    let number = key.parse::<usize>().unwrap_or(10);
                    let index = if number == 0 { 9 } else { number - 1 };
                    if index < self.tabs.len() {
                        self.select_tab(index, cx);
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
            "left" => self.move_selection_horizontal(-1, mods.shift, cx),
            "right" => self.move_selection_horizontal(1, mods.shift, cx),
            "pageup" => {
                let rows = self.page_rows();
                self.page_scroll(-rows);
                self.move_selection(-rows, mods.shift, cx);
            }
            "pagedown" => {
                let rows = self.page_rows();
                self.page_scroll(rows);
                self.move_selection(rows, mods.shift, cx);
            }
            "home" => self.select_edge(true, mods.shift, cx),
            "end" => self.select_edge(false, mods.shift, cx),
            "enter" => {
                self.reset_type_ahead();
                self.open_selected(cx);
            }
            "backspace" => {
                if !self.type_ahead_backspace(cx) {
                    self.go_up(cx);
                }
            }
            "f2" => self.begin_rename(cx),
            "f3" => self.begin_search(cx),
            "f4" => self.open_history_menu(cx),
            "f5" => {
                self.finish_rename(cx);
                self.refresh_all(cx);
            }
            "f9" => self.toggle_sidebar_collapsed(cx),
            "f11" => window.toggle_fullscreen(),
            "f10" if mods.shift => self.open_context_menu_keyboard(cx),
            "delete" => {
                if mods.shift {
                    self.request_delete_permanent(cx);
                } else {
                    self.delete_selection(cx);
                }
            }
            "escape" => {
                let had_type_ahead = !self.type_ahead.is_empty();
                self.reset_type_ahead();
                self.reset_pointer_state();
                if had_type_ahead {
                    cx.notify();
                    return;
                }
                if !self.menus.is_empty() {
                    self.menus.clear();
                } else if !self.tab().filter.is_empty() {
                    self.clear_search(cx);
                } else if self.picker.is_some() {
                    self.cancel_picker(cx);
                } else {
                    let tab = self.tab_mut();
                    tab.selected.clear();
                    tab.anchor = None;
                    tab.focus = None;
                }
            }
            "space" if !self.type_ahead.is_empty() => {
                self.type_ahead_select(" ", cx);
            }
            _ => {
                if !mods.function
                    && let Some(ch) = Self::text_char(ks)
                    && ch.chars().count() == 1
                    && !ch.trim().is_empty()
                {
                    if ch == "/" || ch == "~" {
                        self.begin_path_edit_with(ch.to_string(), false, cx);
                    } else {
                        self.menus.clear();
                        self.type_ahead_select(ch, cx);
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn view_modes_expose_layout_metrics() {
        assert_eq!(ViewMode::ALL.len(), 5);
        assert_eq!(ViewMode::Details.label(), "Detalles");
        assert_eq!(ViewMode::LargeIcons.label(), "Iconos grandes");
        assert!(ViewMode::LargeIcons.is_icons());
        assert!(!ViewMode::List.is_icons());
        assert!(!ViewMode::Details.is_icons());
        assert_eq!(ViewMode::Details.row_height(), ROW_HEIGHT);
        assert_eq!(ViewMode::Details.columns(800.0), 1);
        assert_eq!(ViewMode::List.columns(800.0), 1);
        assert_eq!(ViewMode::LargeIcons.columns(240.0), 2);
        assert_eq!(ViewMode::LargeIcons.columns(10.0), 1);
        assert_eq!(ViewMode::MediumIcons.columns(192.0), 2);
        assert_eq!(ViewMode::SmallIcons.columns(160.0), 2);
    }

    #[::core::prelude::v1::test]
    fn menu_position_anchors_clamps_and_flips() {
        let viewport = size(px(1000.), px(600.));
        let menu_size = size(px(220.), px(200.));
        let anchor = MenuAnchor::from_bounds(
            Bounds::new(point(px(100.), px(40.)), size(px(80.), px(30.))),
            false,
        );
        let menu = Menu {
            pos: point(px(0.), px(0.)),
            items: Vec::new(),
            anchor: Some(anchor),
            side: false,
            highlight: None,
            parent_ix: None,
        };
        let pos = menu.resolved_position(viewport, menu_size);
        assert_eq!(f32::from(pos.x), 100.0);
        assert_eq!(f32::from(pos.y), 74.0);

        let right_anchor = MenuAnchor::from_bounds(
            Bounds::new(point(px(900.), px(40.)), size(px(80.), px(30.))),
            true,
        );
        let menu = Menu {
            pos: point(px(0.), px(0.)),
            items: Vec::new(),
            anchor: Some(right_anchor),
            side: false,
            highlight: None,
            parent_ix: None,
        };
        let pos = menu.resolved_position(viewport, menu_size);
        assert_eq!(f32::from(pos.x), 760.0);

        let bottom_anchor = MenuAnchor::from_bounds(
            Bounds::new(point(px(100.), px(500.)), size(px(80.), px(30.))),
            false,
        );
        let menu = Menu {
            pos: point(px(0.), px(0.)),
            items: Vec::new(),
            anchor: Some(bottom_anchor),
            side: false,
            highlight: None,
            parent_ix: None,
        };
        let pos = menu.resolved_position(viewport, menu_size);
        assert_eq!(f32::from(pos.y), 326.0);

        let free_menu = Menu {
            pos: point(px(990.), px(590.)),
            items: Vec::new(),
            anchor: None,
            side: false,
            highlight: None,
            parent_ix: None,
        };
        let pos = free_menu.resolved_position(viewport, menu_size);
        assert_eq!(f32::from(pos.x), 776.0);
        assert_eq!(f32::from(pos.y), 396.0);

        let side_anchor = MenuAnchor {
            left: px(500.),
            right: px(500.),
            bottom: px(120.),
            align_right: false,
        };
        let side_menu = Menu {
            pos: point(px(0.), px(0.)),
            items: Vec::new(),
            anchor: Some(side_anchor),
            side: true,
            highlight: None,
            parent_ix: None,
        };
        let pos = side_menu.resolved_position(viewport, menu_size);
        assert_eq!(f32::from(pos.x), 500.0);
        assert_eq!(f32::from(pos.y), 124.0);

        let flipped_side = Menu {
            pos: point(px(0.), px(0.)),
            items: Vec::new(),
            anchor: Some(MenuAnchor {
                left: px(900.),
                right: px(900.),
                bottom: px(120.),
                align_right: false,
            }),
            side: true,
            highlight: None,
            parent_ix: None,
        };
        let pos = flipped_side.resolved_position(viewport, menu_size);
        assert_eq!(f32::from(pos.x), 676.0);
    }

    #[::core::prelude::v1::test]
    fn rename_state_selects_stem_and_edits() {
        let mut state = RenameState::new(
            PathBuf::from("/tmp/foto.png"),
            "foto.png".into(),
            false,
            true,
        );
        assert_eq!(state.selection, Some((0, 4)));
        assert_eq!(state.cursor, 4);
        state.insert("x");
        assert_eq!(state.text, "x.png");
        assert_eq!(state.cursor, 1);
        assert_eq!(state.selection, None);

        state.insert("hola");
        assert_eq!(state.text, "xhola.png");
        state.backspace();
        assert_eq!(state.text, "xhol.png");
        state.move_left(false);
        state.move_left(false);
        state.delete_forward();
        assert_eq!(state.text, "xhl.png");
        state.move_home(false);
        state.insert("A");
        assert_eq!(state.text, "Axhl.png");
        state.move_end(false);
        state.insert("!");
        assert_eq!(state.text, "Axhl.png!");
        state.select_all();
        assert_eq!(state.selection, Some((0, state.text.len())));
        state.insert("nuevo.txt");
        assert_eq!(state.text, "nuevo.txt");

        let mut folder = RenameState::new(
            PathBuf::from("/tmp/carpeta.vieja"),
            "carpeta.vieja".into(),
            true,
            true,
        );
        assert_eq!(folder.selection, Some((0, 13)));
        folder.move_left(true);
        assert_eq!(folder.selection, Some((0, 12)));
        folder.move_right(true);
        assert_eq!(folder.selection, Some((0, 13)));
        folder.move_home(false);
        assert_eq!(folder.cursor, 0);
        folder.move_end(true);
        assert_eq!(folder.selection, Some((0, 13)));
    }

    #[::core::prelude::v1::test]
    fn rename_mouse_clicks_place_caret_clear_selection_and_drag_select() {
        let mut state = RenameState::new(
            PathBuf::from("/tmp/hola mundo"),
            "hola mundo".into(),
            false,
            true,
        );
        state.text = "hola mundo".into();
        state.cursor = state.text.len();
        state.selection = Some((0, state.text.len()));
        state.view_start.set(0);
        state.view_end.set(state.text.len());
        state
            .text_bounds
            .set(Bounds::new(point(px(10.), px(0.)), size(px(200.), px(16.))));

        assert!(state.mouse_down(50.0, false, 1));
        assert_eq!(state.selection, None);
        assert!(state.cursor > 0 && state.cursor < state.text.len());
        assert!(state.mouse_up());

        assert!(state.mouse_down(10.0, false, 1));
        assert_eq!(state.cursor, 0);
        assert_eq!(state.selection, None);
        assert!(state.mouse_drag(55.0));
        assert_eq!(state.selection, Some((0, 6)));
        assert_eq!(state.cursor, 6);
        assert!(state.mouse_up());

        assert!(state.mouse_down(15.0, true, 1));
        assert_eq!(state.selection, Some((0, 1)));
        assert_eq!(state.cursor, 1);
        assert!(state.mouse_up());

        assert!(state.mouse_down(50.0, false, 2));
        assert_eq!(state.selection, Some((5, 10)));
        assert_eq!(state.cursor, 10);
        assert!(state.mouse_up());

        assert!(state.mouse_down(22.0, false, 1));
        assert_eq!(state.selection, None);
        assert_eq!(state.cursor, 1);
        assert!(state.mouse_up());
    }

    #[::core::prelude::v1::test]
    fn path_edit_mouse_click_clears_selection_and_drag_selects() {
        let text = "/home/spin/Documentos";
        let mut edit = PathEdit::new_with_selection(text.into(), true);
        assert_eq!(edit.selection, Some((0, text.len())));
        edit.view_start.set(0);
        edit.view_end.set(text.len());
        edit.text_bounds
            .set(Bounds::new(point(px(0.), px(0.)), size(px(400.), px(16.))));
        let x_for = |byte: usize| -> f32 {
            text[..byte]
                .chars()
                .map(|ch| crate::ui::rename_char_width_sized(ch, crate::ui::RENAME_TEXT_SIZE))
                .sum()
        };

        assert!(edit.mouse_down_at(x_for(6), false, 1));
        assert_eq!(edit.selection, None);
        assert_eq!(edit.cursor, 6);
        assert!(edit.mouse_up());
        assert!(!edit.mouse_drag_at(x_for(10)));
        assert_eq!(edit.selection, None);

        assert!(edit.mouse_down_at(x_for(6), false, 1));
        assert!(edit.mouse_drag_at(x_for(10)));
        assert_eq!(edit.selection, Some((6, 10)));
        assert_eq!(&edit.text[6..10], "spin");
        assert_eq!(edit.cursor, 10);
        assert!(edit.mouse_up());
        assert!(!edit.mouse_drag_at(x_for(12)));

        assert!(edit.mouse_down_at(x_for(8), false, 2));
        assert_eq!(edit.selection, Some((6, 10)));
        assert_eq!(edit.cursor, 10);
        assert!(edit.mouse_up());

        assert!(edit.mouse_down_at(x_for(8), true, 1));
        assert_eq!(edit.selection, Some((6, 8)));
        assert_eq!(edit.cursor, 8);
        assert!(edit.mouse_up());

        assert!(edit.mouse_down_at(x_for(8), false, 3));
        assert_eq!(edit.selection, Some((0, text.len())));
        assert!(!edit.mouse_up());
    }

    #[::core::prelude::v1::test]
    fn executable_files_open_by_running_and_chmod_updates_detection() {
        let dir = std::env::temp_dir().join(format!("fm-app-executable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("script.sh");
        std::fs::write(&file, b"#!/bin/sh\nexit 0\n").unwrap();
        assert!(!is_executable_file(&file));
        assert!(!is_executable_file(&dir));
        assert!(!is_executable_file(&dir.join("missing")));

        props::set_mode(&file, 0o755).unwrap();
        assert!(is_executable_file(&file));
        props::set_mode(&file, 0o644).unwrap();
        assert!(!is_executable_file(&file));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[::core::prelude::v1::test]
    fn rename_multiline_maps_clicks_to_wrapped_lines() {
        let mut state = RenameState::new(
            PathBuf::from("/tmp/Nueva carpeta (2)"),
            "Nueva carpeta (2)".into(),
            true,
            true,
        );
        state.apply_view_mode(ViewMode::LargeIcons);
        assert!(state.multiline);
        assert_eq!(state.text_size, crate::ui::RENAME_ICON_TEXT_SIZE);
        state.text_bounds.set(Bounds::new(
            point(px(10.), px(20.)),
            size(px(81.69), px(30.)),
        ));
        state.cursor = state.text.len();
        state.selection = None;
        assert_eq!(state.byte_at(10.0, 20.0), 0);
        assert_eq!(state.byte_at(10.0, 36.0), 14);
        assert_eq!(state.byte_at(1000.0, 36.0), state.text.len());
        state
            .text_bounds
            .set(Bounds::new(point(px(0.), px(0.)), size(px(81.69), px(30.))));
        assert_eq!(state.byte_at(0.0, 16.0), 14);
        assert_eq!(state.byte_at(0.0, 0.0), 0);
    }

    #[::core::prelude::v1::test]
    fn rename_word_range_selects_tokens_and_punctuation() {
        assert_eq!(rename_word_range("archivo_002.txt", 3), (0, 11));
        assert_eq!(rename_word_range("archivo_002.txt", 11), (11, 12));
        assert_eq!(rename_word_range("archivo_002.txt", 12), (12, 15));
        assert_eq!(rename_word_range("hola mundo", 6), (5, 10));
        assert_eq!(rename_word_range("hola mundo", 4), (4, 5));
        assert_eq!(rename_word_range("niño_áé", 2), (0, 10));
        assert_eq!(rename_word_range("", 0), (0, 0));
        assert_eq!(rename_word_range("abc", 99), (0, 3));
    }

    #[::core::prelude::v1::test]
    fn rename_word_delete_and_text_helpers() {
        let mut state = RenameState::new(
            PathBuf::from("/tmp/mi foto final.png"),
            "mi foto final.png".into(),
            false,
            true,
        );
        state.move_end(false);
        state.delete_word_back();
        assert_eq!(state.text, "mi foto ");
        state.delete_word_back();
        assert_eq!(state.text, "mi ");
        state.move_home(false);
        state.delete_word_forward();
        assert_eq!(state.text, " ");

        let mut text = String::from("hola mundo");
        let mut cursor = text.len();
        let mut selection = None;
        text_move_home(&text, &mut cursor, &mut selection, true);
        assert_eq!(selection, Some((0, text.len())));
        text_insert(&mut text, &mut cursor, &mut selection, "adios mundo");
        assert_eq!(text, "adios mundo");
        cursor = text.len();
        text_delete_word_back(&mut text, &mut cursor, &mut selection);
        assert_eq!(text, "adios ");
        text_move_home(&text, &mut cursor, &mut selection, false);
        text_delete_word_forward(&mut text, &mut cursor, &mut selection);
        assert_eq!(text, " ");
    }

    #[::core::prelude::v1::test]
    fn rename_state_with_hidden_extension_keeps_or_replaces_extension() {
        let mut state = RenameState::new(
            PathBuf::from("/tmp/documento.txt"),
            "documento.txt".into(),
            false,
            false,
        );
        assert_eq!(state.text, "documento");
        assert_eq!(state.selection, Some((0, 9)));
        assert_eq!(state.cursor, 9);
        assert_eq!(state.hidden_ext.as_deref(), Some(".txt"));
        assert_eq!(state.final_name(), "documento.txt");
        state.insert("prueba");
        assert_eq!(state.text, "prueba");
        assert_eq!(state.final_name(), "prueba.txt");
        state.select_all();
        state.insert("prueba.txt");
        assert_eq!(state.final_name(), "prueba.txt");
        state.select_all();
        state.insert("prueba.md");
        assert_eq!(state.final_name(), "prueba.md");
        state.select_all();
        state.insert("prueba");
        assert_eq!(state.final_name(), "prueba.txt");

        let folder = RenameState::new(
            PathBuf::from("/tmp/carpeta.vieja"),
            "carpeta.vieja".into(),
            true,
            false,
        );
        assert_eq!(folder.text, "carpeta.vieja");
        assert_eq!(folder.hidden_ext, None);
        assert_eq!(folder.final_name(), "carpeta.vieja");

        let mut shown = RenameState::new(
            PathBuf::from("/tmp/documento.txt"),
            "documento.txt".into(),
            false,
            true,
        );
        assert_eq!(shown.text, "documento.txt");
        assert_eq!(shown.selection, Some((0, 9)));
        assert_eq!(shown.hidden_ext, None);
        shown.insert("prueba.txt");
        assert_eq!(shown.final_name(), "prueba.txt.txt");
    }

    #[::core::prelude::v1::test]
    fn rename_word_navigation_uses_word_boundaries() {
        let mut state = RenameState::new(
            PathBuf::from("/tmp/hola mundo final.txt"),
            "hola mundo final.txt".into(),
            false,
            true,
        );
        state.move_end(false);
        state.move_word_left(false);
        assert_eq!(state.cursor, 11);
        state.move_word_left(false);
        assert_eq!(state.cursor, 5);
        state.insert("X");
        assert_eq!(state.text, "hola Xmundo final.txt");

        let mut state = RenameState::new(
            PathBuf::from("/tmp/hola mundo final.txt"),
            "hola mundo final.txt".into(),
            false,
            true,
        );
        state.move_home(false);
        state.move_word_right(false);
        assert_eq!(state.cursor, 4);
        state.insert("X");
        assert_eq!(state.text, "holaX mundo final.txt");
    }

    #[::core::prelude::v1::test]
    fn undo_actions_restore_files() {
        let dir = std::env::temp_dir().join(format!("fm-app-undo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        std::fs::write(&a, b"hola").unwrap();
        let b = ops::rename(&a, "b.txt").unwrap();
        let outcome = execute_undo(UndoAction::Rename {
            from: a.clone(),
            to: b.clone(),
        });
        assert!(outcome.errors.is_empty());
        assert_eq!(outcome.restored, vec![a.clone()]);
        assert!(a.exists());
        assert!(!b.exists());

        let dest = dir.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let report = ops::copy_into_report(std::slice::from_ref(&a), &dest, true);
        let outcome = execute_undo(UndoAction::Move {
            pairs: report.moved,
        });
        assert!(outcome.errors.is_empty());
        assert!(a.exists());
        assert!(!dest.join("a.txt").exists());

        let created = ops::new_folder(&dir).unwrap();
        let outcome = execute_undo(UndoAction::Created {
            path: created.clone(),
            is_dir: true,
            content: Vec::new(),
        });
        assert!(outcome.errors.is_empty());
        assert!(!created.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_menu(items: Vec<MenuItem>) -> Menu {
        Menu {
            pos: point(px(100.), px(80.)),
            items,
            anchor: None,
            side: false,
            highlight: None,
            parent_ix: None,
        }
    }

    fn test_item(label: &str, action: MenuAction, enabled: bool) -> MenuItem {
        menu_item(label, None, None, action, enabled, false, false)
    }

    fn test_anchor() -> MenuAnchor {
        MenuAnchor {
            left: px(300.),
            right: px(300.),
            bottom: px(120.),
            align_right: false,
        }
    }

    #[::core::prelude::v1::test]
    fn menu_stack_opens_replaces_and_closes_submenus() {
        let sub_a = vec![test_item("A1", MenuAction::Noop, true)];
        let sub_b = vec![test_item("B1", MenuAction::Noop, true)];
        let mut menus = vec![test_menu(vec![
            test_item("Uno", MenuAction::Noop, true),
            menu_item_submenu("Sub A", None, sub_a.clone(), true, false),
            menu_item_submenu("Sub B", None, sub_b.clone(), true, false),
            menu_item_submenu("Sub deshabilitado", None, sub_a, false, false),
            test_item("Sin submenú", MenuAction::Noop, true),
        ])];
        let anchor = test_anchor();
        assert!(submenu_push(&mut menus, 1, anchor));
        assert_eq!(menus.len(), 2);
        assert_eq!(menus[1].parent_ix, Some(1));
        assert!(menus[1].side);
        assert_eq!(menus[1].items.len(), 1);
        assert_eq!(menus[1].items[0].label, "A1");
        assert!(menus[1].anchor.is_some());
        assert_eq!(f32::from(menus[1].pos.x), 300.0);
        assert_eq!(f32::from(menus[1].pos.y), 124.0);

        assert!(!submenu_push(&mut menus, 1, anchor));
        assert_eq!(menus.len(), 2);

        assert!(submenu_push(&mut menus, 2, anchor));
        assert_eq!(menus.len(), 2);
        assert_eq!(menus[1].parent_ix, Some(2));
        assert_eq!(menus[1].items[0].label, "B1");

        assert!(!submenu_push(&mut menus, 3, anchor));
        assert_eq!(menus.len(), 2);
        assert_eq!(menus[1].parent_ix, Some(2));

        assert!(!submenu_push(&mut menus, 4, anchor));
        assert_eq!(menus.len(), 2);

        assert!(submenu_close(&mut menus));
        assert_eq!(menus.len(), 1);
        assert!(!submenu_close(&mut menus));
        assert_eq!(menus.len(), 1);
    }

    #[::core::prelude::v1::test]
    fn menu_hover_sets_highlight_and_switches_submenus() {
        let mut menus = vec![test_menu(vec![
            test_item("Uno", MenuAction::Noop, true),
            menu_item_submenu(
                "Sub A",
                None,
                vec![test_item("A1", MenuAction::Noop, true)],
                true,
                false,
            ),
            test_item("Dos", MenuAction::Noop, true),
        ])];
        let anchor = test_anchor();
        assert!(hover_menu(&mut menus, 1, Some(anchor)));
        assert_eq!(menus[0].highlight, Some(1));
        assert_eq!(menus.len(), 2);
        assert_eq!(menus[1].parent_ix, Some(1));

        assert!(hover_menu(&mut menus, 1, None));
        assert_eq!(menus.len(), 2);

        assert!(hover_menu(&mut menus, 2, Some(anchor)));
        assert_eq!(menus[0].highlight, Some(2));
        assert_eq!(menus.len(), 1);

        assert!(!hover_menu(&mut menus, 9, None));
        assert_eq!(menus[0].highlight, Some(2));
    }

    #[::core::prelude::v1::test]
    fn menu_unhover_clears_matching_highlight_and_pointer_leave_closes_submenu() {
        let mut menus = vec![test_menu(vec![
            test_item("Uno", MenuAction::Noop, true),
            menu_item_submenu(
                "Sub",
                None,
                vec![test_item("A", MenuAction::Noop, true)],
                true,
                false,
            ),
        ])];
        let anchor = test_anchor();
        assert!(hover_menu(&mut menus, 1, Some(anchor)));
        assert_eq!(menus[0].highlight, Some(1));
        assert_eq!(menus.len(), 2);
        assert!(!unhover_menu(&mut menus, 0));
        assert_eq!(menus[0].highlight, Some(1));
        assert!(!unhover_menu(&mut menus, 1));
        assert_eq!(menus[0].highlight, Some(1));
        assert_eq!(menus.len(), 2);
        assert!(hover_menu(&mut menus, 0, Some(anchor)));
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].highlight, Some(0));
        assert!(clear_menu_pointer_state(&mut menus));
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].highlight, None);
        assert!(!clear_menu_pointer_state(&mut menus));

        let mut single = vec![test_menu(vec![test_item("Uno", MenuAction::Noop, true)])];
        assert!(hover_menu(&mut single, 0, None));
        assert!(clear_menu_pointer_state(&mut single));
        assert_eq!(single[0].highlight, None);
    }

    #[::core::prelude::v1::test]
    fn menu_keyboard_highlight_includes_quick_actions_and_skips_disabled() {
        let mut menus = vec![test_menu(vec![
            test_item("Cortar", MenuAction::Cut, true),
            test_item("Copiar", MenuAction::Copy, true),
            test_item("Deshabilitado", MenuAction::Noop, false),
            menu_item_submenu(
                "Sub",
                None,
                vec![test_item("A", MenuAction::Noop, true)],
                true,
                false,
            ),
            test_item("Final", MenuAction::Noop, true),
        ])];
        assert!(move_menu_highlight(&mut menus, 1));
        assert_eq!(menus[0].highlight, Some(0));
        assert!(move_menu_highlight(&mut menus, 1));
        assert_eq!(menus[0].highlight, Some(1));
        assert!(move_menu_highlight(&mut menus, 1));
        assert_eq!(menus[0].highlight, Some(3));
        assert!(move_menu_highlight(&mut menus, 1));
        assert_eq!(menus[0].highlight, Some(4));
        assert!(move_menu_highlight(&mut menus, 1));
        assert_eq!(menus[0].highlight, Some(0));
        assert!(move_menu_highlight(&mut menus, -1));
        assert_eq!(menus[0].highlight, Some(4));

        let anchor = test_anchor();
        assert!(submenu_push(&mut menus, 3, anchor));
        assert_eq!(menus.len(), 2);
        assert!(move_menu_highlight(&mut menus, 1));
        assert_eq!(menus.len(), 2);
        assert_eq!(menus[1].highlight, Some(0));
    }

    #[::core::prelude::v1::test]
    fn menu_keyboard_anchor_uses_root_position() {
        let menus = vec![test_menu(vec![test_item("A", MenuAction::Noop, true)])];
        let anchor = menu_keyboard_anchor(&menus, 2);
        assert_eq!(f32::from(anchor.left), 400.0);
        assert_eq!(f32::from(anchor.right), 400.0);
        assert_eq!(f32::from(anchor.bottom), 184.0);
        assert!(!anchor.align_right);
    }

    fn history_entry(path: &Path) -> HistoryEntry {
        HistoryEntry::new(path.to_path_buf())
    }

    #[::core::prelude::v1::test]
    fn history_step_skips_and_prunes_missing_folders() {
        let dir = std::env::temp_dir().join(format!("fm-app-history-{}", std::process::id()));
        let a = dir.join("a");
        let b = dir.join("b");
        let c = dir.join("c");
        let reset = || {
            let _ = std::fs::remove_dir_all(&dir);
            for path in [&a, &b, &c] {
                std::fs::create_dir_all(path).unwrap();
            }
        };

        reset();
        let mut history = vec![history_entry(&a), history_entry(&b), history_entry(&c)];
        history[0].scroll_offset = 12.0;
        history[0].focus = Some(a.join("hijo"));
        history[0].selected.insert(a.join("hijo"));
        let mut pos = 2;
        std::fs::remove_dir(&b).unwrap();
        assert_eq!(
            history_step_state(&mut history, &mut pos, false),
            Some(a.clone())
        );
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].path, a);
        assert_eq!(history[1].path, c);
        assert_eq!(history[0].scroll_offset, 12.0);
        assert_eq!(history[0].focus, Some(a.join("hijo")));
        assert!(history[0].selected.contains(&a.join("hijo")));
        assert_eq!(pos, 0);
        assert_eq!(
            history_step_state(&mut history, &mut pos, true),
            Some(c.clone())
        );
        assert_eq!(pos, 1);

        reset();
        let mut history = vec![history_entry(&a), history_entry(&b), history_entry(&c)];
        let mut pos = 0;
        std::fs::remove_dir(&b).unwrap();
        assert_eq!(
            history_step_state(&mut history, &mut pos, true),
            Some(c.clone())
        );
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].path, a);
        assert_eq!(history[1].path, c);
        assert_eq!(pos, 1);

        reset();
        let mut history = vec![history_entry(&a), history_entry(&b), history_entry(&c)];
        let mut pos = 2;
        std::fs::remove_dir(&a).unwrap();
        std::fs::remove_dir(&b).unwrap();
        assert_eq!(history_step_state(&mut history, &mut pos, false), None);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].path, c);
        assert_eq!(pos, 0);

        reset();
        let mut history = vec![history_entry(&a), history_entry(&b), history_entry(&c)];
        let mut pos = 0;
        std::fs::remove_dir(&b).unwrap();
        std::fs::remove_dir(&c).unwrap();
        assert_eq!(history_step_state(&mut history, &mut pos, true), None);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].path, a);
        assert_eq!(pos, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[::core::prelude::v1::test]
    fn settings_parse_serialize_roundtrip() {
        let defaults = Settings::default();
        assert_eq!(defaults.theme, ThemeChoice::System);
        assert_eq!(defaults.default_view, ViewMode::Details);
        assert_eq!(defaults.sort_key, SortKey::Name);
        assert!(defaults.sort_asc);
        assert_eq!(defaults.sidebar_width, 240.0);
        assert_eq!(defaults.icon_size, 96.0);
        assert!(defaults.show_extensions);
        assert!(defaults.folders_first);
        assert!(defaults.previews);
        assert!(!defaults.show_hidden);
        assert!(!defaults.sidebar_collapsed);
        assert!(!defaults.default_explorer);
        assert!(defaults.previous_explorer.is_empty());
        assert!(!defaults.details_pane);
        assert!(!defaults.preview_pane);
        assert_eq!(defaults.search_scope, SearchScope::CurrentFolder);

        let custom = Settings {
            theme: ThemeChoice::Dark,
            show_hidden: true,
            show_extensions: false,
            folders_first: false,
            sort_key: SortKey::Modified,
            sort_asc: false,
            default_view: ViewMode::LargeIcons,
            previews: false,
            sidebar_width: 300.0,
            sidebar_collapsed: true,
            icon_size: 128.0,
            default_explorer: true,
            previous_explorer: "org.gnome.Nautilus.desktop".into(),
            details_pane: true,
            preview_pane: true,
            search_scope: SearchScope::AllSubfolders,
        };
        let serialized = serialize_settings(&custom);
        assert!(serialized.contains("default_explorer=true\n"));
        assert!(serialized.contains("previous_explorer=org.gnome.Nautilus.desktop\n"));
        assert!(serialized.contains("details_pane=true\n"));
        assert!(serialized.contains("preview_pane=true\n"));
        assert!(serialized.contains("search_scope=all\n"));
        assert!(serialized.contains("sort_key=modified\n"));
        assert!(serialized.contains("sort_asc=false\n"));
        let parsed = parse_settings(&serialized);
        assert_eq!(parsed.theme, ThemeChoice::Dark);
        assert!(parsed.show_hidden);
        assert!(!parsed.show_extensions);
        assert!(!parsed.folders_first);
        assert_eq!(parsed.sort_key, SortKey::Modified);
        assert!(!parsed.sort_asc);
        assert_eq!(parsed.default_view, ViewMode::LargeIcons);
        assert!(!parsed.previews);
        assert_eq!(parsed.sidebar_width, 300.0);
        assert!(parsed.sidebar_collapsed);
        assert_eq!(parsed.icon_size, 128.0);
        assert!(parsed.default_explorer);
        assert_eq!(parsed.previous_explorer, "org.gnome.Nautilus.desktop");
        assert!(parsed.details_pane);
        assert!(parsed.preview_pane);
        assert_eq!(parsed.search_scope, SearchScope::AllSubfolders);

        assert_eq!(
            parse_settings("search_scope=current\n").search_scope,
            SearchScope::CurrentFolder
        );
        assert_eq!(
            parse_settings("search_scope=todas\n").search_scope,
            SearchScope::AllSubfolders
        );
        assert_eq!(
            parse_settings("search_scope=invalido\n").search_scope,
            SearchScope::CurrentFolder
        );
        assert_eq!(parse_settings("").search_scope, SearchScope::CurrentFolder);
        assert_eq!(
            parse_settings("sort_key=tamaño\nsort_asc=no\n").sort_key,
            SortKey::Size
        );
        assert!(!parse_settings("sort_asc=false\n").sort_asc);
        assert_eq!(
            parse_settings("sort_key=invalido\nsort_asc=quizas\n").sort_key,
            SortKey::Name
        );
        assert!(parse_settings("sort_asc=quizas\n").sort_asc);

        let parsed = parse_settings(
            "theme=light\nshow_hidden=1\nsidebar_width=999\nunknown=x\ndefault_view=lista\nicon_size=999\n",
        );
        assert_eq!(parsed.theme, ThemeChoice::Light);
        assert!(parsed.show_hidden);
        assert_eq!(parsed.sidebar_width, 360.0);
        assert_eq!(parsed.default_view, ViewMode::List);
        assert_eq!(parsed.icon_size, 160.0);
        assert!(!parsed.default_explorer);
        assert!(parsed.previous_explorer.is_empty());
        assert!(!parsed.details_pane);
        assert!(!parsed.preview_pane);

        let parsed = parse_settings("sidebar_width=10\ntheme=oscuro\nicon_size=10\n");
        assert_eq!(parsed.sidebar_width, 160.0);
        assert_eq!(parsed.theme, ThemeChoice::Dark);
        assert_eq!(parsed.icon_size, 48.0);

        let parsed = parse_settings("default_explorer=1\nprevious_explorer= thunar.desktop \n");
        assert!(parsed.default_explorer);
        assert_eq!(parsed.previous_explorer, "thunar.desktop");

        let parsed = parse_settings("details_pane=1\npreview_pane=true\n");
        assert!(parsed.details_pane);
        assert!(parsed.preview_pane);
    }

    #[::core::prelude::v1::test]
    fn transfer_conflicts_skip_same_folder() {
        let dir = std::env::temp_dir().join(format!("fm-app-conflicts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let src_dir = dir.join("origen");
        let dest_dir = dir.join("destino");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dest_dir).unwrap();
        let src = src_dir.join("archivo.txt");
        std::fs::write(&src, b"uno").unwrap();

        assert!(transfer_conflicts(std::slice::from_ref(&src), &src_dir).is_empty());
        let dotted = src_dir.join(".").join("archivo.txt");
        assert!(transfer_conflicts(std::slice::from_ref(&dotted), &src_dir).is_empty());

        let dest_file = dest_dir.join("archivo.txt");
        std::fs::write(&dest_file, b"viejo").unwrap();
        let conflicts = transfer_conflicts(std::slice::from_ref(&src), &dest_dir);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].source, src);
        assert_eq!(conflicts[0].target, dest_file);

        let missing = dir.join("no-existe.txt");
        assert!(transfer_conflicts(&[missing], &dest_dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[::core::prelude::v1::test]
    fn tab_drop_target_picks_hovered_or_nearest_tab() {
        let mut bounds = HashMap::new();
        bounds.insert(
            0,
            Bounds::new(point(px(10.), px(4.)), size(px(100.), px(30.))),
        );
        bounds.insert(
            1,
            Bounds::new(point(px(112.), px(4.)), size(px(100.), px(30.))),
        );
        bounds.insert(
            2,
            Bounds::new(point(px(214.), px(4.)), size(px(100.), px(30.))),
        );
        assert_eq!(tab_drop_target(&bounds, point(px(50.), px(15.))), Some(0));
        assert_eq!(tab_drop_target(&bounds, point(px(150.), px(15.))), Some(1));
        assert_eq!(tab_drop_target(&bounds, point(px(300.), px(15.))), Some(2));
        assert_eq!(tab_drop_target(&bounds, point(px(105.), px(15.))), Some(0));
        assert_eq!(tab_drop_target(&bounds, point(px(320.), px(15.))), Some(2));
        assert_eq!(tab_drop_target(&bounds, point(px(150.), px(200.))), None);
    }

    #[::core::prelude::v1::test]
    fn icon_size_metrics_scale_and_clamp() {
        assert_eq!(clamp_icon_size(10.0), 48.0);
        assert_eq!(clamp_icon_size(500.0), 160.0);
        assert_eq!(clamp_icon_size(f32::NAN), 96.0);
        assert_eq!(clamp_icon_size(120.0), 120.0);

        assert_eq!(icon_size_for_value(100.0, ViewMode::LargeIcons), 100.0);
        assert!((icon_size_for_value(100.0, ViewMode::MediumIcons) - 67.0).abs() < 0.001);
        assert_eq!(icon_size_for_value(100.0, ViewMode::SmallIcons), 50.0);
        assert_eq!(icon_size_for_value(100.0, ViewMode::Details), 24.0);

        assert_eq!(
            cell_size_for_value(100.0, ViewMode::LargeIcons),
            (124.0, 152.0)
        );
        assert_eq!(
            cell_size_for_value(100.0, ViewMode::SmallIcons),
            (74.0, 102.0)
        );
        let (_, list_h) = cell_size_for_value(100.0, ViewMode::List);
        assert!((list_h - 25.0).abs() < 0.001);
        let (_, details_h) = cell_size_for_value(100.0, ViewMode::Details);
        assert!((details_h - 29.1667).abs() < 0.01);
        assert_eq!(cell_size_for_value(96.0, ViewMode::List), (240.0, 24.0));
        assert_eq!(
            cell_size_for_value(96.0, ViewMode::Details),
            (0.0, ROW_HEIGHT)
        );

        assert_eq!(columns_for_value(100.0, ViewMode::LargeIcons, 248.0), 2);
        assert_eq!(columns_for_value(100.0, ViewMode::LargeIcons, 100.0), 1);
        assert_eq!(columns_for_value(100.0, ViewMode::Details, 800.0), 1);
        assert_eq!(columns_for_value(48.0, ViewMode::SmallIcons, 100.0), 2);
    }

    #[::core::prelude::v1::test]
    fn entries_equal_compares_names_dates_sizes_and_kinds() {
        let mut a = vec![
            fs::entry_for(PathBuf::from("/tmp/a.txt"), "a.txt".into(), String::new()),
            fs::entry_for(PathBuf::from("/tmp/b"), "b".into(), String::new()),
        ];
        let mut b = a.clone();
        assert!(entries_equal(&a, &b));
        b[0].size += 1;
        assert!(!entries_equal(&a, &b));
        b = a.clone();
        b[1].kind = fs::EntryKind::Dir;
        assert!(!entries_equal(&a, &b));
        b = a.clone();
        b[0].modified = Some(SystemTime::UNIX_EPOCH);
        assert!(!entries_equal(&a, &b));
        b = a.clone();
        b.pop();
        assert!(!entries_equal(&a, &b));
        a[0].name = "otro.txt".into();
        assert!(!entries_equal(&a, &b));
    }

    #[::core::prelude::v1::test]
    fn lru_order_tracks_recent_paths_and_evicts_oldest() {
        let mut order = VecDeque::new();
        let a = PathBuf::from("/a");
        let b = PathBuf::from("/b");
        let c = PathBuf::from("/c");
        let d = PathBuf::from("/d");
        assert_eq!(lru_insert(&mut order, &a, 3), None);
        assert_eq!(lru_insert(&mut order, &b, 3), None);
        assert_eq!(lru_insert(&mut order, &c, 3), None);
        assert_eq!(lru_insert(&mut order, &a, 3), None);
        assert_eq!(order, VecDeque::from(vec![b.clone(), c.clone(), a.clone()]));
        assert_eq!(lru_insert(&mut order, &d, 3), Some(b));
        assert_eq!(order, VecDeque::from(vec![c, a.clone(), d]));
        assert_eq!(lru_insert(&mut order, &a, 3), None);
        assert_eq!(order.len(), 3);
        assert_eq!(order.back(), Some(&a));
    }

    #[::core::prelude::v1::test]
    fn thumb_cache_keeps_entries_under_limit_across_folders() {
        let mut order = VecDeque::from(vec![
            PathBuf::from("/carpeta-a/foto1.png"),
            PathBuf::from("/carpeta-a/foto2.png"),
        ]);
        let visible = HashSet::from([PathBuf::from("/carpeta-b/foto1.png")]);
        assert!(thumb_cache_evictions(&mut order, &visible, THUMB_CACHE_LIMIT).is_empty());
        assert_eq!(order.len(), 2);
    }

    #[::core::prelude::v1::test]
    fn thumb_cache_evicts_least_recent_non_visible_entries() {
        let mut order = VecDeque::from(vec![
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/c"),
            PathBuf::from("/d"),
        ]);
        let visible = HashSet::from([PathBuf::from("/a"), PathBuf::from("/d")]);
        let evicted = thumb_cache_evictions(&mut order, &visible, 2);
        assert_eq!(evicted, vec![PathBuf::from("/b"), PathBuf::from("/c")]);
        assert_eq!(
            order,
            VecDeque::from(vec![PathBuf::from("/a"), PathBuf::from("/d")])
        );
    }

    #[::core::prelude::v1::test]
    fn thumb_cache_keeps_several_folders_without_reloading() {
        let mut order = VecDeque::new();
        for folder in ["a", "b", "c"] {
            for i in 0..10 {
                order.push_back(PathBuf::from(format!("/{folder}/foto{i}.png")));
            }
        }
        let visible = HashSet::from([PathBuf::from("/c/foto0.png")]);
        assert!(thumb_cache_evictions(&mut order, &visible, THUMB_CACHE_LIMIT).is_empty());
        assert_eq!(order.len(), 30);
    }

    #[::core::prelude::v1::test]
    fn thumb_cache_never_evicts_visible_entries() {
        let mut order = VecDeque::from(vec![
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/c"),
        ]);
        let visible: HashSet<PathBuf> = order.iter().cloned().collect();
        assert!(thumb_cache_evictions(&mut order, &visible, 2).is_empty());
        assert_eq!(order.len(), 3);
    }

    #[::core::prelude::v1::test]
    fn path_edit_supports_selection_words_and_clicks() {
        let mut edit = PathEdit::new_with_selection("/home/spin/Documentos".into(), true);
        assert_eq!(edit.cursor, edit.text.len());
        assert_eq!(edit.selection, Some((0, edit.text.len())));
        edit.set_cursor(5);
        assert_eq!(edit.cursor, 5);
        assert_eq!(edit.selection, None);
        edit.insert("X");
        assert_eq!(edit.text, "/homeX/spin/Documentos");
        edit.move_word_right(false);
        assert_eq!(edit.cursor, 11);
        edit.move_word_left(false);
        assert_eq!(edit.cursor, 7);
        edit.move_left(true);
        assert_eq!(edit.selection, Some((6, 7)));
        edit.move_right(false);
        assert_eq!(edit.cursor, 7);
        assert_eq!(edit.selection, None);
        edit.select_all();
        edit.insert("/tmp");
        assert_eq!(edit.text, "/tmp");
        edit.move_home(false);
        edit.delete_forward();
        assert_eq!(edit.text, "tmp");
        edit.move_end(false);
        edit.delete_word_back();
        assert_eq!(edit.text, "");

        let mut typed = PathEdit::new_with_selection("/".into(), false);
        assert_eq!(typed.cursor, 1);
        assert_eq!(typed.selection, None);
        typed.insert("tmp");
        assert_eq!(typed.text, "/tmp");
        let mut tilde = PathEdit::new_with_selection("~".into(), false);
        tilde.insert("/Descargas");
        assert_eq!(tilde.text, "~/Descargas");
    }

    #[::core::prelude::v1::test]
    fn status_counts_folders_files_and_selection() {
        let mut folder = fs::entry_for(
            PathBuf::from("/tmp/carpeta"),
            "carpeta".into(),
            String::new(),
        );
        folder.kind = fs::EntryKind::Dir;
        let file_a = fs::entry_for(PathBuf::from("/tmp/a.txt"), "a.txt".into(), String::new());
        let mut file_b = fs::entry_for(PathBuf::from("/tmp/b.pdf"), "b.pdf".into(), String::new());
        file_b.size = 2048;
        let entries = vec![folder, file_a, file_b];
        let visible = vec![0, 1, 2];
        let mut selected = HashSet::new();
        let counts = compute_status_counts(&entries, &visible, &selected);
        assert_eq!(counts.folders, 1);
        assert_eq!(counts.files, 2);
        assert_eq!(counts.total_bytes, 2048);
        assert_eq!(counts.selected_count, 0);
        assert_eq!(counts.selected_folders, 0);
        assert_eq!(counts.selected_files, 0);
        assert_eq!(counts.selected_name, None);
        assert_eq!(counts.selected_kind, None);
        assert!(!counts.selected_is_dir);

        selected.insert(PathBuf::from("/tmp/carpeta"));
        let counts = compute_status_counts(&entries, &visible, &selected);
        assert_eq!(counts.selected_count, 1);
        assert_eq!(counts.selected_name.as_deref(), Some("carpeta"));
        assert_eq!(counts.selected_kind.as_deref(), Some("carpeta"));
        assert!(counts.selected_is_dir);
        assert_eq!(counts.selected_folders, 1);
        assert_eq!(counts.selected_files, 0);
        assert_eq!(counts.selected_size, None);
        assert_eq!(counts.selected_bytes, 0);

        selected.clear();
        selected.insert(PathBuf::from("/tmp/b.pdf"));
        let counts = compute_status_counts(&entries, &visible, &selected);
        assert_eq!(counts.selected_name.as_deref(), Some("b.pdf"));
        assert_eq!(counts.selected_kind.as_deref(), Some("documento PDF"));
        assert!(!counts.selected_is_dir);
        assert_eq!(counts.selected_folders, 0);
        assert_eq!(counts.selected_files, 1);
        assert_eq!(counts.selected_size, Some(2048));
        assert_eq!(counts.selected_bytes, 2048);

        selected.insert(PathBuf::from("/tmp/a.txt"));
        selected.insert(PathBuf::from("/tmp/carpeta"));
        let counts = compute_status_counts(&entries, &visible, &selected);
        assert_eq!(counts.selected_count, 3);
        assert_eq!(counts.selected_name, None);
        assert_eq!(counts.selected_kind, None);
        assert_eq!(counts.selected_size, None);
        assert!(!counts.selected_is_dir);
        assert_eq!(counts.selected_folders, 1);
        assert_eq!(counts.selected_files, 2);
        assert_eq!(counts.selected_bytes, 2048);
    }

    #[::core::prelude::v1::test]
    fn status_helpers_only_report_errors() {
        assert_eq!(result_status(Ok(())), None);
        assert_eq!(
            result_status(Err("fallo".into())),
            Some("Error: fallo".into())
        );
        assert_eq!(errors_status(&[]), None);
        assert_eq!(
            errors_status(&["a".into(), "b".into()]),
            Some("Error: a; b".into())
        );
    }

    #[::core::prelude::v1::test]
    fn theme_choice_labels_and_sidebar_clamp() {
        assert_eq!(ThemeChoice::System.label(), "Sistema");
        assert_eq!(ThemeChoice::Light.label(), "Claro");
        assert_eq!(ThemeChoice::Dark.label(), "Oscuro");
        assert_eq!(clamp_sidebar_width(100.0), 160.0);
        assert_eq!(clamp_sidebar_width(500.0), 360.0);
        assert_eq!(clamp_sidebar_width(f32::NAN), 240.0);
        assert_eq!(clamp_sidebar_width(200.0), 200.0);
    }

    #[::core::prelude::v1::test]
    fn rect_geometry_normalizes_clamps_and_intersects() {
        let rect = RectF::from_points(30.0, 40.0, 10.0, 20.0);
        assert_eq!(
            rect,
            RectF {
                left: 10.0,
                top: 20.0,
                right: 30.0,
                bottom: 40.0,
            }
        );
        assert!(!rect.is_empty());
        assert!(RectF::from_points(5.0, 5.0, 5.0, 9.0).is_empty());
        let clamped = RectF::from_points(-10.0, -5.0, 150.0, 90.0).clamp_to(100.0, 80.0);
        assert_eq!(
            clamped,
            RectF {
                left: 0.0,
                top: 0.0,
                right: 100.0,
                bottom: 80.0,
            }
        );
        let item = RectF {
            left: 0.0,
            top: 0.0,
            right: 50.0,
            bottom: 50.0,
        };
        assert!(rect.intersects(&item));
        assert!(!rect.intersects(&RectF {
            left: 30.0,
            top: 20.0,
            right: 60.0,
            bottom: 40.0,
        }));
    }

    #[::core::prelude::v1::test]
    fn marquee_hits_icon_grid_cells_and_respects_scroll() {
        let icons = ListMetrics {
            view_mode: ViewMode::LargeIcons,
            columns: 4,
            cell_w: 100.0,
            row_h: 120.0,
            offset: 0.0,
            count: 10,
        };
        let rect = RectF::from_points(90.0, 110.0, 190.0, 130.0);
        assert_eq!(icons.hit_indices(&rect), vec![0, 1, 4, 5]);
        let scrolled = ListMetrics {
            offset: 120.0,
            ..icons
        };
        let top_left = RectF::from_points(0.0, 0.0, 50.0, 20.0);
        assert_eq!(scrolled.hit_indices(&top_left), vec![4]);
        assert_eq!(
            scrolled.hit_indices(&RectF::from_points(0.0, 0.0, 50.0, 0.0)),
            Vec::<usize>::new()
        );
    }

    #[::core::prelude::v1::test]
    fn marquee_hits_full_width_rows_in_list_and_details() {
        let rows = ListMetrics {
            view_mode: ViewMode::Details,
            columns: 1,
            cell_w: 600.0,
            row_h: 28.0,
            offset: 28.0,
            count: 5,
        };
        let rect = RectF::from_points(10.0, 30.0, 100.0, 60.0);
        assert_eq!(rows.hit_indices(&rect), vec![2, 3]);
        let list_rows = ListMetrics {
            view_mode: ViewMode::List,
            ..rows
        };
        assert_eq!(list_rows.hit_indices(&rect), vec![2, 3]);
        let below = RectF::from_points(0.0, 120.0, 600.0, 130.0);
        assert_eq!(rows.hit_indices(&below), Vec::<usize>::new());
        let row_one = RectF::from_points(550.0, 1.0, 590.0, 5.0);
        assert_eq!(rows.hit_indices(&row_one), vec![1]);
    }

    #[::core::prelude::v1::test]
    fn marquee_recomputes_selection_and_keeps_base() {
        let base: HashSet<PathBuf> = [PathBuf::from("/base")].into_iter().collect();
        let mut selected: HashSet<PathBuf> = [
            PathBuf::from("/base"),
            PathBuf::from("/b"),
            PathBuf::from("/c"),
        ]
        .into_iter()
        .collect();
        let mut previous: HashSet<PathBuf> = [PathBuf::from("/b"), PathBuf::from("/c")]
            .into_iter()
            .collect();
        let hits: HashSet<PathBuf> = [PathBuf::from("/c"), PathBuf::from("/d")]
            .into_iter()
            .collect();
        assert!(apply_marquee_hits(
            &mut selected,
            &base,
            &mut previous,
            hits
        ));
        let expected: HashSet<PathBuf> = [
            PathBuf::from("/base"),
            PathBuf::from("/c"),
            PathBuf::from("/d"),
        ]
        .into_iter()
        .collect();
        assert_eq!(selected, expected);
        let previous_expected: HashSet<PathBuf> = expected.difference(&base).cloned().collect();
        assert_eq!(previous, previous_expected);
        let same = previous.clone();
        assert!(!apply_marquee_hits(
            &mut selected,
            &base,
            &mut previous,
            same
        ));
        assert!(apply_marquee_hits(
            &mut selected,
            &base,
            &mut previous,
            HashSet::new()
        ));
        assert_eq!(selected, base);
        assert!(previous.is_empty());
    }

    #[::core::prelude::v1::test]
    fn marquee_ignores_gaps_between_icon_cells() {
        let icons = ListMetrics {
            view_mode: ViewMode::LargeIcons,
            columns: 4,
            cell_w: 100.0,
            row_h: 120.0,
            offset: 0.0,
            count: 10,
        };
        let horizontal_gap = RectF::from_points(93.0, 20.0, 107.0, 100.0);
        assert_eq!(icons.hit_indices(&horizontal_gap), Vec::<usize>::new());
        let vertical_gap = RectF::from_points(20.0, 114.0, 80.0, 126.0);
        assert_eq!(icons.hit_indices(&vertical_gap), Vec::<usize>::new());
        let left_edge = RectF::from_points(0.0, 20.0, 6.0, 100.0);
        assert_eq!(icons.hit_indices(&left_edge), Vec::<usize>::new());
        let inside = RectF::from_points(8.0, 8.0, 92.0, 112.0);
        assert_eq!(icons.hit_indices(&inside), vec![0]);
    }

    #[::core::prelude::v1::test]
    fn tab_strip_layout_keeps_every_tab_visible() {
        let single = tab_strip_layout(1050.0, 1);
        assert_eq!(single.active_w, 240.0);
        assert!(single.show_active_title);

        let ten = tab_strip_layout(1050.0, 10);
        assert_eq!(ten.active_w, 148.0);
        assert!(ten.inactive_w > 90.0 && ten.inactive_w < 105.0);
        assert!(ten.show_active_title && ten.show_inactive_title);
        assert!(ten.active_w > ten.inactive_w);

        let thirty = tab_strip_layout(1050.0, 30);
        assert_eq!(thirty.active_w, 148.0);
        assert!(thirty.inactive_w >= 28.0 && thirty.inactive_w < 31.0);
        assert!(thirty.show_active_title && !thirty.show_inactive_title);

        let forty = tab_strip_layout(1050.0, 40);
        assert_eq!(forty.active_w, 148.0);
        assert!(forty.inactive_w < 28.0 && forty.inactive_w > 16.0);
        assert!(forty.show_active_title && !forty.show_inactive_title);
        assert!(forty.active_w > forty.inactive_w * 4.0);
        let eighty = tab_strip_layout(1022.0, 80);
        assert_eq!(eighty.active_w, 148.0);
        assert!(eighty.show_active_title && !eighty.show_inactive_title);
        assert!(eighty.inactive_w > 4.0);

        for count in [1usize, 5, 10, 20, 30, 40, 60, 100] {
            let layout = tab_strip_layout(1050.0, count);
            let total = layout.active_w
                + (count - 1) as f32 * layout.inactive_w
                + TAB_GAP * (count - 1) as f32;
            assert!(total <= 1051.0, "count {count} total {total}");
            assert!(layout.active_w > 0.0 && layout.inactive_w > 0.0);
        }
        let squeezed = tab_strip_layout(1050.0, 100);
        assert_eq!(squeezed.active_w, 148.0);
        assert!(squeezed.show_active_title && !squeezed.show_inactive_title);
        let tiny = tab_strip_layout(100.0, 10);
        assert!(tiny.active_w > 0.0 && tiny.inactive_w > 0.0);
        assert!(tiny.active_w + 9.0 * tiny.inactive_w + 9.0 * TAB_GAP <= 100.5);
    }

    #[::core::prelude::v1::test]
    fn filter_tabs_matches_title_and_path_terms() {
        let tabs: Vec<Tab> = ["/tmp/Carpeta 01", "/tmp/Carpeta 13", "/tmp/Documentos"]
            .into_iter()
            .map(|path| Tab::new(PathBuf::from(path)))
            .collect();
        assert_eq!(filter_tabs(&tabs, ""), vec![0, 1, 2]);
        assert_eq!(filter_tabs(&tabs, "carpeta 13"), vec![1]);
        assert_eq!(filter_tabs(&tabs, "documentos"), vec![2]);
        assert_eq!(filter_tabs(&tabs, "carpeta"), vec![0, 1]);
        assert_eq!(filter_tabs(&tabs, "CARPETA"), vec![0, 1]);
        assert!(filter_tabs(&tabs, "inexistente").is_empty());
        let accented: Vec<Tab> = ["/tmp/España", "/tmp/Niño"]
            .into_iter()
            .map(|path| Tab::new(PathBuf::from(path)))
            .collect();
        assert_eq!(filter_tabs(&accented, "espana"), vec![0]);
        assert_eq!(filter_tabs(&accented, "NINO"), vec![1]);
    }

    #[::core::prelude::v1::test]
    fn drop_validation_rejects_self_descendants_and_same_parent_moves() {
        assert!(!can_drop_paths(&[], Path::new("/tmp"), false));
        assert!(!can_drop_paths(
            &[PathBuf::from("/tmp/a")],
            Path::new("/tmp"),
            false
        ));
        assert!(can_drop_paths(
            &[PathBuf::from("/tmp/a")],
            Path::new("/tmp"),
            true
        ));
        assert!(can_drop_paths(
            &[PathBuf::from("/tmp/a")],
            Path::new("/"),
            false
        ));
        assert!(!can_drop_paths(
            &[PathBuf::from("/usr")],
            Path::new("/usr/bin"),
            false
        ));
        assert!(!can_drop_paths(
            &[PathBuf::from("/usr")],
            Path::new("/usr/bin"),
            true
        ));
        assert!(!can_drop_paths(
            &[PathBuf::from("/usr/bin")],
            Path::new("/usr/bin"),
            false
        ));
        assert!(can_drop_paths(
            &[PathBuf::from("/usr/bin/env")],
            Path::new("/tmp"),
            false
        ));
        assert!(!can_drop_paths(
            &[PathBuf::from("/usr/bin/env")],
            Path::new("/usr/bin/env"),
            false
        ));
        assert!(can_drop_to_trash(&[PathBuf::from("/usr/bin/env")]));
        assert!(!can_drop_to_trash(&[]));
        let trash = places::trash_dir();
        assert!(!can_drop_to_trash(std::slice::from_ref(&trash)));
        assert!(!can_drop_to_trash(&[trash.join("archivo.txt")]));
    }
}
