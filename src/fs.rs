use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryKind {
    Dir,
    File,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub ext: String,
    pub hidden: bool,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Dir
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Modified,
    Type,
    Size,
}

pub fn list_dir(path: &Path) -> Result<Vec<Entry>, String> {
    let reader = fs::read_dir(path).map_err(|e| format!("No se pudo abrir la carpeta: {e}"))?;
    let mut entries = Vec::new();
    for item in reader.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let entry_path = item.path();
        let meta = fs::metadata(&entry_path).or_else(|_| fs::symlink_metadata(&entry_path));
        let (kind, size, modified) = match meta {
            Ok(m) => {
                let kind = if m.is_dir() {
                    EntryKind::Dir
                } else if m.is_file() {
                    EntryKind::File
                } else {
                    EntryKind::Other
                };
                let size = if m.is_dir() { 0 } else { m.len() };
                (kind, size, m.modified().ok())
            }
            Err(_) => (EntryKind::Other, 0, None),
        };
        let ext = entry_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let hidden = name.starts_with('.');
        entries.push(Entry {
            name,
            path: entry_path,
            kind,
            size,
            modified,
            ext,
            hidden,
        });
    }
    Ok(entries)
}

pub fn sort_entries(entries: &mut [Entry], key: SortKey, ascending: bool) {
    entries.sort_by(|a, b| {
        let dirs = b.is_dir().cmp(&a.is_dir());
        if dirs != Ordering::Equal {
            return dirs;
        }
        let ord = match key {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Type => type_label(a)
                .cmp(type_label(b))
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if ascending { ord } else { ord.reverse() }
    });
}

pub fn visible_indices(entries: &[Entry], query: &str, show_hidden: bool) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            (show_hidden || !e.hidden) && (q.is_empty() || e.name.to_lowercase().contains(&q))
        })
        .map(|(i, _)| i)
        .collect()
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().flat_map(char::to_lowercase).peekable();
    let mut bi = b.chars().flat_map(char::to_lowercase).peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let na = take_number(&mut ai);
                    let nb = take_number(&mut bi);
                    if na != nb {
                        return na.cmp(&nb);
                    }
                } else {
                    ai.next();
                    bi.next();
                    if ca != cb {
                        return ca.cmp(&cb);
                    }
                }
            }
        }
    }
}

fn take_number<I: Iterator<Item = char>>(it: &mut std::iter::Peekable<I>) -> u64 {
    let mut n = 0u64;
    while let Some(&c) = it.peek() {
        let Some(d) = c.to_digit(10) else { break };
        n = n.saturating_mul(10).saturating_add(u64::from(d));
        it.next();
    }
    n
}

pub fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return "0 KB".into();
    }
    let b = bytes as f64;
    if b < 1024.0 {
        return "1 KB".into();
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut value = b / 1024.0;
    let mut idx = 0;
    while value >= 1024.0 && idx < units.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    let rounded = (value * 10.0).round() / 10.0;
    if rounded < 10.0 && rounded.fract() > 0.01 {
        format!("{rounded:.1} {}", units[idx])
    } else {
        format!("{rounded:.0} {}", units[idx])
    }
}

pub fn format_date(time: SystemTime) -> String {
    let secs = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&secs, &mut tm);
    }
    format!(
        "{:02}/{:02}/{:04} {:02}:{:02}",
        tm.tm_mday,
        tm.tm_mon + 1,
        tm.tm_year + 1900,
        tm.tm_hour,
        tm.tm_min
    )
}

pub fn type_label(entry: &Entry) -> &'static str {
    type_label_for(entry.is_dir(), &entry.ext)
}

pub fn type_label_for(is_dir: bool, ext: &str) -> &'static str {
    if is_dir {
        return "Carpeta de archivos";
    }
    match ext {
        "pdf" => "Archivo PDF",
        "txt" | "md" | "log" | "rst" => "Documento de texto",
        "doc" | "docx" | "odt" => "Documento de Word",
        "xls" | "xlsx" | "ods" | "csv" => "Hoja de cálculo",
        "ppt" | "pptx" | "odp" => "Presentación",
        "png" => "Imagen PNG",
        "jpg" | "jpeg" => "Imagen JPEG",
        "gif" => "Imagen GIF",
        "webp" => "Imagen WebP",
        "svg" => "Imagen SVG",
        "bmp" | "ico" | "tiff" | "heic" => "Imagen",
        "mp3" => "Archivo de audio MP3",
        "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" => "Archivo de audio",
        "mp4" | "m4v" => "Vídeo MP4",
        "mkv" => "Vídeo MKV",
        "avi" => "Vídeo AVI",
        "mov" => "Vídeo MOV",
        "webm" => "Vídeo WebM",
        "zip" => "Carpeta comprimida (en zip)",
        "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" => "Archivo comprimido",
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "java" | "kt"
        | "go" | "sh" | "bash" | "zsh" | "html" | "css" | "json" | "toml" | "yaml" | "yml"
        | "xml" | "sql" | "lua" | "rb" | "php" | "swift" | "dart" => "Archivo de código",
        "ttf" | "otf" | "woff" | "woff2" => "Archivo de fuente",
        "appimage" | "deb" | "rpm" | "run" | "bin" | "exe" | "msi" => "Aplicación",
        _ => "Archivo",
    }
}

pub fn file_icon(entry: &Entry) -> &'static str {
    if entry.is_dir() {
        return "folder";
    }
    match entry.ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tiff" | "heic" => {
            "image"
        }
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" => "music_note_2",
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" => "video",
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" => "archive",
        "pdf" => "document_pdf",
        "ttf" | "otf" | "woff" | "woff2" => "text_font",
        "csv" | "xls" | "xlsx" | "ods" => "table",
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "java" | "kt"
        | "go" | "sh" | "bash" | "zsh" | "html" | "css" | "json" | "toml" | "yaml" | "yml"
        | "xml" | "sql" | "lua" | "rb" | "php" | "swift" | "dart" => "code",
        "txt" | "md" | "log" | "conf" | "cfg" | "ini" | "rst" | "doc" | "docx" | "odt" => {
            "text_description"
        }
        "appimage" | "deb" | "rpm" | "run" | "bin" | "exe" | "msi" => "app_generic",
        _ => "document",
    }
}

pub fn file_icon_color(entry: &Entry, palette: crate::theme::Palette) -> u32 {
    if entry.is_dir() {
        return palette.folder_front;
    }
    match entry.ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tiff" | "heic" => {
            0x0078D4
        }
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" => 0x9B4F96,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" => 0xE3008C,
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" => 0xC19C00,
        "pdf" => 0xD13438,
        "csv" | "xls" | "xlsx" | "ods" => 0x107C10,
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "java" | "kt"
        | "go" | "sh" | "bash" | "zsh" | "html" | "css" | "json" | "toml" | "yaml" | "yml"
        | "xml" | "sql" | "lua" | "rb" | "php" | "swift" | "dart" => 0x0078D4,
        "appimage" | "deb" | "rpm" | "run" | "bin" | "exe" | "msi" => 0x0078D4,
        _ => palette.icon_muted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: EntryKind, size: u64, ext: &str) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from(name),
            kind,
            size,
            modified: None,
            ext: ext.into(),
            hidden: name.starts_with('.'),
        }
    }

    #[test]
    fn natural_order_handles_numbers() {
        assert_eq!(natural_cmp("file2", "file10"), Ordering::Less);
        assert_eq!(natural_cmp("File10", "file2"), Ordering::Greater);
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "b"), Ordering::Less);
    }

    #[test]
    fn folders_sort_first_and_direction_applies() {
        let mut entries = vec![
            entry("b.txt", EntryKind::File, 10, "txt"),
            entry("a", EntryKind::Dir, 0, ""),
            entry("a.txt", EntryKind::File, 5, "txt"),
        ];
        sort_entries(&mut entries, SortKey::Name, true);
        assert_eq!(entries[0].name, "a");
        assert_eq!(entries[1].name, "a.txt");
        assert_eq!(entries[2].name, "b.txt");
        sort_entries(&mut entries, SortKey::Name, false);
        assert_eq!(entries[0].name, "a");
        assert_eq!(entries[1].name, "b.txt");
        assert_eq!(entries[2].name, "a.txt");
    }

    #[test]
    fn size_format_matches_windows_style() {
        assert_eq!(format_size(0), "0 KB");
        assert_eq!(format_size(500), "1 KB");
        assert_eq!(format_size(1024), "1 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(12 * 1024), "12 KB");
        assert_eq!(format_size(1024 * 1024), "1 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3 GB");
    }

    #[test]
    fn filter_hides_dotfiles_unless_enabled() {
        let entries = vec![
            entry("visible.txt", EntryKind::File, 1, "txt"),
            entry(".hidden", EntryKind::File, 1, ""),
        ];
        assert_eq!(visible_indices(&entries, "", false), vec![0]);
        assert_eq!(visible_indices(&entries, "", true), vec![0, 1]);
        assert_eq!(visible_indices(&entries, "VIS", false), vec![0]);
        assert!(visible_indices(&entries, "nope", false).is_empty());
    }

    #[test]
    fn list_dir_reads_entries() {
        let dir = std::env::temp_dir().join(format!("fm-fs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("note.txt"), b"hola").unwrap();
        let entries = list_dir(&dir).unwrap();
        assert_eq!(entries.len(), 2);
        let note = entries.iter().find(|e| e.name == "note.txt").unwrap();
        assert_eq!(note.kind, EntryKind::File);
        assert_eq!(note.size, 4);
        assert_eq!(type_label(note), "Documento de texto");
        let sub = entries.iter().find(|e| e.name == "sub").unwrap();
        assert!(sub.is_dir());
        let _ = fs::remove_dir_all(&dir);
    }
}
