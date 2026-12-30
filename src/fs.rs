use std::cmp::Ordering;
use std::fs;
use std::os::unix::fs::PermissionsExt;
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
    pub created: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    #[allow(dead_code)]
    pub permissions: u32,
    pub is_symlink: bool,
    #[allow(dead_code)]
    pub target: Option<PathBuf>,
    pub ext: String,
    pub hidden: bool,
    /// Parent folder shown for search results; empty for normal listings.
    #[allow(dead_code)]
    pub location: String,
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
    Created,
    Accessed,
    Type,
    Size,
}

pub fn entry_for(path: PathBuf, name: String, location: String) -> Entry {
    let link_meta = fs::symlink_metadata(&path);
    let is_symlink = link_meta
        .as_ref()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    let meta = link_meta.or_else(|_| fs::metadata(&path));
    let (kind, size, modified, created, accessed, permissions) = match meta {
        Ok(m) => {
            let kind = if is_symlink {
                EntryKind::Other
            } else if m.is_dir() {
                EntryKind::Dir
            } else if m.is_file() {
                EntryKind::File
            } else {
                EntryKind::Other
            };
            let size = if m.is_dir() { 0 } else { m.len() };
            (
                kind,
                size,
                m.modified().ok(),
                m.created().ok(),
                m.accessed().ok(),
                m.permissions().mode(),
            )
        }
        Err(_) => (EntryKind::Other, 0, None, None, None, 0),
    };
    let target = if is_symlink {
        fs::read_link(&path).ok()
    } else {
        None
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let hidden = name.starts_with('.');
    Entry {
        name,
        path,
        kind,
        size,
        modified,
        created,
        accessed,
        permissions,
        is_symlink,
        target,
        ext,
        hidden,
        location,
    }
}

pub fn list_dir(path: &Path) -> Result<Vec<Entry>, String> {
    let reader = fs::read_dir(path).map_err(|e| format!("No se pudo abrir la carpeta: {e}"))?;
    let mut entries = Vec::new();
    for item in reader.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        entries.push(entry_for(item.path(), name, String::new()));
    }
    Ok(entries)
}

fn direction(ord: Ordering, ascending: bool) -> Ordering {
    if ascending { ord } else { ord.reverse() }
}

#[allow(dead_code)]
pub fn sort_entries(entries: &mut [Entry], key: SortKey, ascending: bool) {
    sort_entries_with(entries, key, ascending, true);
}

pub fn sort_entries_with(
    entries: &mut [Entry],
    key: SortKey,
    ascending: bool,
    folders_first: bool,
) {
    entries.sort_by(|a, b| {
        if folders_first {
            let dirs = b.is_dir().cmp(&a.is_dir());
            if dirs != Ordering::Equal {
                return dirs;
            }
        }
        let primary = match key {
            SortKey::Name => direction(natural_cmp(&a.name, &b.name), ascending),
            SortKey::Modified => date_order(a.modified, b.modified, ascending),
            SortKey::Created => date_order(a.created, b.created, ascending),
            SortKey::Accessed => date_order(a.accessed, b.accessed, ascending),
            SortKey::Type => direction(natural_cmp(type_label(a), type_label(b)), ascending),
            SortKey::Size => direction(a.size.cmp(&b.size), ascending),
        };
        if primary != Ordering::Equal {
            return primary;
        }
        natural_cmp(&a.name, &b.name)
    });
}

fn date_order(a: Option<SystemTime>, b: Option<SystemTime>, ascending: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => direction(x.cmp(&y), ascending),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

pub fn visible_indices(entries: &[Entry], query: &str, show_hidden: bool) -> Vec<usize> {
    let q = fold_text(query.trim());
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            (show_hidden || !e.hidden) && (q.is_empty() || fold_text(&e.name).contains(&q))
        })
        .map(|(i, _)| i)
        .collect()
}

#[derive(Clone, Copy)]
struct CollationChar {
    ch: char,
    weight: u32,
}

fn collate_char(c: char) -> CollationChar {
    let folded = match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' => 'a',
        'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
        other => other.to_ascii_lowercase(),
    };
    let weight = if c == 'ñ' || c == 'Ñ' {
        ('n' as u32) * 2 + 1
    } else {
        (folded as u32) * 2
    };
    CollationChar { ch: folded, weight }
}

pub fn fold_text(text: &str) -> String {
    text.chars().map(|c| collate_char(c).ch).collect()
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().map(collate_char).peekable();
    let mut bi = b.chars().map(collate_char).peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.ch.is_ascii_digit() && cb.ch.is_ascii_digit() {
                    let na = take_number(&mut ai);
                    let nb = take_number(&mut bi);
                    if na != nb {
                        return na.cmp(&nb);
                    }
                } else {
                    ai.next();
                    bi.next();
                    if ca.weight != cb.weight {
                        return ca.weight.cmp(&cb.weight);
                    }
                }
            }
        }
    }
}

fn take_number<I: Iterator<Item = CollationChar>>(it: &mut std::iter::Peekable<I>) -> u64 {
    let mut n = 0u64;
    while let Some(&item) = it.peek() {
        let Some(d) = item.ch.to_digit(10) else { break };
        n = n.saturating_mul(10).saturating_add(u64::from(d));
        it.next();
    }
    n
}

fn group_thousands(digits: &str) -> String {
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

fn format_spanish_number(value: f64, decimals: usize) -> String {
    let formatted = format!("{value:.decimals$}");
    let (integer, fraction) = match formatted.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (formatted.as_str(), None),
    };
    let grouped = group_thousands(integer);
    match fraction {
        Some(fraction) if decimals > 0 => format!("{grouped},{fraction}"),
        _ => grouped,
    }
}

pub fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return "0 KB".into();
    }
    let b = bytes as f64;
    if b < 1024.0 {
        return "1 KB".into();
    }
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
    format!("{} {}", format_spanish_number(value, decimals), units[idx])
}

#[allow(dead_code)]
pub fn format_size_grouped(bytes: u64) -> String {
    format!("{} bytes", group_thousands(&bytes.to_string()))
}

fn local_tm(time: SystemTime) -> libc::tm {
    let secs = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&secs, &mut tm);
    }
    tm
}

pub fn format_date(time: SystemTime) -> String {
    let tm = local_tm(time);
    format!(
        "{:02}/{:02}/{:04} {:02}:{:02}",
        tm.tm_mday,
        tm.tm_mon + 1,
        tm.tm_year + 1900,
        tm.tm_hour,
        tm.tm_min
    )
}

#[allow(dead_code)]
pub fn format_date_full(time: SystemTime) -> String {
    let tm = local_tm(time);
    format!(
        "{:02}/{:02}/{:04} {:02}:{:02}:{:02}",
        tm.tm_mday,
        tm.tm_mon + 1,
        tm.tm_year + 1900,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

pub fn type_label(entry: &Entry) -> &'static str {
    type_label_parts(entry.is_dir(), entry.is_symlink, &entry.ext)
}

pub fn type_label_parts(is_dir: bool, is_symlink: bool, ext: &str) -> &'static str {
    if is_symlink {
        return "acceso directo";
    }
    type_label_for(is_dir, ext)
}

pub fn type_label_for(is_dir: bool, ext: &str) -> &'static str {
    if is_dir {
        return "carpeta";
    }
    match ext {
        "pdf" => "documento PDF",
        "txt" | "log" | "rst" | "conf" | "cfg" | "ini" => "documento de texto sin formato",
        "doc" | "docx" | "odt" => "documento de Word",
        "csv" => "hoja de cálculo CSV",
        "json" => "archivo JSON",
        "md" => "documento Markdown",
        "rtf" => "documento de texto enriquecido",
        "xls" | "xlsx" | "ods" => "hoja de cálculo",
        "ppt" | "pptx" | "odp" => "presentación",
        "png" => "imagen PNG",
        "jpg" | "jpeg" => "imagen JPEG",
        "gif" => "imagen GIF",
        "webp" => "imagen WebP",
        "svg" => "imagen SVG",
        "bmp" | "ico" | "tiff" | "tif" | "heic" => "imagen",
        "mp3" => "archivo de audio MP3",
        "flac" | "ogg" | "oga" | "wav" | "m4a" | "aac" | "opus" => "archivo de audio",
        "mp4" | "m4v" => "vídeo MP4",
        "mkv" => "vídeo MKV",
        "avi" => "vídeo AVI",
        "mov" => "vídeo MOV",
        "webm" => "vídeo WebM",
        "wmv" => "vídeo WMV",
        "flv" => "vídeo FLV",
        "zip" => "carpeta comprimida (en zip)",
        "7z" => "archivo 7z",
        "rar" => "archivo RAR",
        "tar" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "tbz2" | "zst" => "archivo comprimido",
        "rs" | "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "java"
        | "kt" | "go" | "sh" | "bash" | "zsh" | "html" | "htm" | "css" | "toml" | "yaml"
        | "yml" | "xml" | "sql" | "lua" | "rb" | "php" | "swift" | "dart" => "archivo de código",
        "ttf" | "otf" | "woff" | "woff2" => "archivo de fuente",
        "appimage" => "paquete de aplicación AppImage",
        "deb" => "paquete Debian",
        "apk" => "paquete Android",
        "rpm" => "paquete RPM",
        "run" | "bin" | "exe" | "msi" => "aplicación",
        "desktop" | "lnk" | "url" => "acceso directo",
        "iso" | "img" => "imagen de disco",
        "torrent" => "archivo torrent",
        _ => "archivo",
    }
}

pub fn file_icon(entry: &Entry) -> &'static str {
    file_icon_name(entry.is_dir(), entry.is_symlink, &entry.ext)
}

pub fn file_icon_name(is_dir: bool, is_symlink: bool, ext: &str) -> &'static str {
    if is_symlink {
        return "file_unknown";
    }
    if is_dir {
        return "folder";
    }
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tiff" | "tif"
        | "heic" => "file_image",
        "mp3" | "flac" | "ogg" | "oga" | "wav" | "m4a" | "aac" | "opus" => "file_audio",
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" => "file_video",
        "zip" => "file_zip",
        "tar" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "tbz2" | "7z" | "rar" | "zst" => {
            "file_archive"
        }
        "pdf" => "file_pdf",
        "ttf" | "otf" | "woff" | "woff2" => "file_font",
        "csv" => "file_csv",
        "xls" | "xlsx" | "ods" => "file_xls",
        "ppt" | "pptx" | "odp" => "file_ppt",
        "doc" | "docx" | "odt" => "file_doc",
        "md" => "file_md",
        "txt" | "log" | "conf" | "cfg" | "ini" | "rst" | "rtf" => "file_txt",
        "rs" | "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "java"
        | "kt" | "go" | "html" | "htm" | "css" | "json" | "toml" | "yaml" | "yml" | "xml"
        | "sql" | "lua" | "rb" | "php" | "swift" | "dart" => "file_code",
        "sh" | "bash" | "zsh" | "run" => "file_terminal",
        "appimage" => "file_appimage",
        "deb" | "rpm" => "file_deb",
        "apk" => "file_apk",
        "exe" | "msi" | "bin" | "desktop" | "lnk" | "url" => "file_exe",
        "iso" | "img" => "file_iso",
        _ => "file_unknown",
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
            created: None,
            accessed: None,
            permissions: 0o644,
            is_symlink: false,
            target: None,
            ext: ext.into(),
            hidden: name.starts_with('.'),
            location: String::new(),
        }
    }

    #[test]
    fn natural_order_handles_numbers() {
        assert_eq!(natural_cmp("file2", "file10"), Ordering::Less);
        assert_eq!(natural_cmp("File10", "file2"), Ordering::Greater);
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "b"), Ordering::Less);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Less);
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
    fn sort_keeps_unknown_dates_last_and_ties_by_name() {
        let mut entries = vec![
            entry("sin-fecha.txt", EntryKind::File, 1, "txt"),
            entry("viejo.txt", EntryKind::File, 1, "txt"),
            entry("nuevo.txt", EntryKind::File, 1, "txt"),
        ];
        entries[1].modified = Some(SystemTime::UNIX_EPOCH);
        entries[2].modified = Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(60));
        sort_entries(&mut entries, SortKey::Modified, true);
        assert_eq!(entries[0].name, "viejo.txt");
        assert_eq!(entries[1].name, "nuevo.txt");
        assert_eq!(entries[2].name, "sin-fecha.txt");
        sort_entries(&mut entries, SortKey::Modified, false);
        assert_eq!(entries[0].name, "nuevo.txt");
        assert_eq!(entries[1].name, "viejo.txt");
        assert_eq!(entries[2].name, "sin-fecha.txt");

        let mut by_size = vec![
            entry("b.txt", EntryKind::File, 5, "txt"),
            entry("a.txt", EntryKind::File, 5, "txt"),
            entry("c.txt", EntryKind::File, 9, "txt"),
        ];
        sort_entries(&mut by_size, SortKey::Size, false);
        assert_eq!(by_size[0].name, "c.txt");
        assert_eq!(by_size[1].name, "a.txt");
        assert_eq!(by_size[2].name, "b.txt");
    }

    #[test]
    fn size_format_matches_windows_style() {
        assert_eq!(format_size(0), "0 KB");
        assert_eq!(format_size(500), "1 KB");
        assert_eq!(format_size(1024), "1,00 KB");
        assert_eq!(format_size(1536), "1,50 KB");
        assert_eq!(format_size(12 * 1024), "12,0 KB");
        assert_eq!(format_size(1024 * 1024), "1,00 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3,00 GB");
        assert_eq!(format_size(1000 * 1024), "1.000 KB");
        assert_eq!(format_size(1000 * 1024 + 512), "1.000,5 KB");
        assert_eq!(format_size_grouped(1234), "1.234 bytes");
        assert_eq!(format_size_grouped(42), "42 bytes");
    }

    #[test]
    fn accents_sort_with_base_letters_and_new_keys_work() {
        assert_eq!(natural_cmp("árbol", "barco"), Ordering::Less);
        assert_eq!(natural_cmp("niño", "nube"), Ordering::Less);
        assert_eq!(natural_cmp("canción", "casa"), Ordering::Less);
        let mut entries = vec![
            entry("b.txt", EntryKind::File, 1, "txt"),
            entry("a.txt", EntryKind::File, 1, "txt"),
        ];
        entries[0].created = Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10));
        entries[1].created = Some(SystemTime::UNIX_EPOCH);
        sort_entries(&mut entries, SortKey::Created, true);
        assert_eq!(entries[0].name, "a.txt");
        sort_entries_with(&mut entries, SortKey::Name, true, false);
        assert_eq!(entries[0].name, "a.txt");
    }

    #[test]
    fn spanish_collation_places_enye_between_n_and_o() {
        assert_eq!(natural_cmp("n", "ñ"), Ordering::Less);
        assert_eq!(natural_cmp("ñ", "o"), Ordering::Less);
        assert_eq!(natural_cmp("na", "ña"), Ordering::Less);
        assert_eq!(natural_cmp("ña", "o"), Ordering::Less);
        assert_eq!(natural_cmp("niño", "nube"), Ordering::Less);
        assert_eq!(natural_cmp("canción", "casa"), Ordering::Less);
        let mut entries = vec![
            entry("o.txt", EntryKind::File, 1, "txt"),
            entry("ñ.txt", EntryKind::File, 1, "txt"),
            entry("na.txt", EntryKind::File, 1, "txt"),
            entry("n.txt", EntryKind::File, 1, "txt"),
        ];
        sort_entries(&mut entries, SortKey::Name, true);
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["n.txt", "na.txt", "ñ.txt", "o.txt"]);
        sort_entries_with(&mut entries, SortKey::Name, false, false);
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["o.txt", "ñ.txt", "na.txt", "n.txt"]);

        let mut accented = vec![
            entry("o.txt", EntryKind::File, 1, "txt"),
            entry("ñandú.txt", EntryKind::File, 1, "txt"),
            entry("árbol.txt", EntryKind::File, 1, "txt"),
            entry("avión.txt", EntryKind::File, 1, "txt"),
        ];
        sort_entries_with(&mut accented, SortKey::Name, true, false);
        let names: Vec<&str> = accented.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["árbol.txt", "avión.txt", "ñandú.txt", "o.txt"]);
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
        assert_eq!(type_label(note), "documento de texto sin formato");
        assert!(note.location.is_empty());
        let sub = entries.iter().find(|e| e.name == "sub").unwrap();
        assert!(sub.is_dir());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symlinks_are_not_followed_for_kind() {
        let dir = std::env::temp_dir().join(format!("fm-fs-link-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("target")).unwrap();
        std::os::unix::fs::symlink(dir.join("target"), dir.join("link")).unwrap();
        let entries = list_dir(&dir).unwrap();
        let link = entries.iter().find(|entry| entry.name == "link").unwrap();
        assert!(link.is_symlink);
        assert!(!link.is_dir());
        assert_eq!(type_label(link), "acceso directo");
        assert_eq!(link.target.as_deref(), Some(dir.join("target").as_path()));
        assert_ne!(link.permissions, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn type_labels_cover_new_types() {
        assert_eq!(type_label_parts(false, true, "txt"), "acceso directo");
        assert_eq!(type_label_parts(true, true, ""), "acceso directo");
        assert_eq!(type_label_parts(true, false, ""), "carpeta");
        assert_eq!(
            type_label_parts(false, false, "txt"),
            "documento de texto sin formato"
        );
        assert_eq!(type_label_for(false, "csv"), "hoja de cálculo CSV");
        assert_eq!(type_label_for(false, "zip"), "carpeta comprimida (en zip)");
        assert_eq!(type_label_for(false, "desktop"), "acceso directo");
        assert_eq!(type_label_for(true, ""), "carpeta");
        assert_eq!(type_label_for(false, "pdf"), "documento PDF");
        assert_eq!(
            type_label_for(false, "txt"),
            "documento de texto sin formato"
        );
        assert_eq!(
            type_label_for(false, "appimage"),
            "paquete de aplicación AppImage"
        );
        assert_eq!(type_label_for(false, "deb"), "paquete Debian");
        assert_eq!(type_label_for(false, "apk"), "paquete Android");
        assert_eq!(type_label_for(false, "iso"), "imagen de disco");
        assert_eq!(type_label_for(false, "img"), "imagen de disco");
        assert_eq!(type_label_for(false, "desconocido"), "archivo");
    }

    #[test]
    fn type_labels_and_icons_cover_common_extensions() {
        assert_eq!(
            type_label_for(false, "conf"),
            "documento de texto sin formato"
        );
        assert_eq!(file_icon_name(false, false, "conf"), "file_txt");
        assert_eq!(type_label_for(false, "wmv"), "vídeo WMV");
        assert_eq!(file_icon_name(false, false, "wmv"), "file_video");
        assert_eq!(type_label_for(false, "flv"), "vídeo FLV");
        assert_eq!(file_icon_name(false, false, "flv"), "file_video");
        assert_eq!(type_label_for(false, "htm"), "archivo de código");
        assert_eq!(file_icon_name(false, false, "htm"), "file_code");
        assert_eq!(type_label_for(false, "mjs"), "archivo de código");
        assert_eq!(file_icon_name(false, false, "mjs"), "file_code");
        assert_eq!(type_label_for(false, "oga"), "archivo de audio");
        assert_eq!(file_icon_name(false, false, "oga"), "file_audio");
        assert_eq!(type_label_for(false, "tif"), "imagen");
        assert_eq!(file_icon_name(false, false, "tif"), "file_image");
        assert_eq!(type_label_for(false, "tgz"), "archivo comprimido");
        assert_eq!(file_icon_name(false, false, "tgz"), "file_archive");
        assert_eq!(type_label_for(false, "txz"), "archivo comprimido");
        assert_eq!(file_icon_name(false, false, "txz"), "file_archive");
        assert_eq!(type_label_for(false, "tbz2"), "archivo comprimido");
        assert_eq!(file_icon_name(false, false, "tbz2"), "file_archive");
        assert_eq!(
            type_label_for(false, "appimage"),
            "paquete de aplicación AppImage"
        );
        assert_eq!(file_icon_name(false, false, "appimage"), "file_appimage");
    }
}
