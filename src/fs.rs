use std::cmp::Ordering;
use std::fs;
use std::io::Read;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryKind {
    Dir,
    File,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SpecialKind {
    #[default]
    None,
    BlockDevice,
    CharDevice,
    Socket,
    Fifo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScriptKind {
    Python,
    Shell,
    Node,
    Ruby,
    Php,
    Perl,
    Lua,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ContentProbe {
    pub script: Option<ScriptKind>,
    pub is_elf: bool,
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
    /// Regular file with at least one execute bit.
    pub is_executable: bool,
    /// Symlink whose target cannot be resolved.
    pub is_broken_link: bool,
    /// Symlink that resolves to a directory.
    pub link_target_is_dir: bool,
    /// Special filesystem type (block/char device, socket, FIFO).
    pub special: SpecialKind,
    /// Interpreter detected from a `#!` line in extensionless/ambiguous executables.
    pub script: Option<ScriptKind>,
    /// File starts with the ELF magic bytes.
    pub is_elf: bool,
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
    let special = if is_symlink {
        SpecialKind::None
    } else {
        match link_meta.as_ref().ok().map(|m| m.file_type()) {
            Some(file_type) if file_type.is_block_device() => SpecialKind::BlockDevice,
            Some(file_type) if file_type.is_char_device() => SpecialKind::CharDevice,
            Some(file_type) if file_type.is_socket() => SpecialKind::Socket,
            Some(file_type) if file_type.is_fifo() => SpecialKind::Fifo,
            _ => SpecialKind::None,
        }
    };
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
    let (is_broken_link, link_target_is_dir) = if is_symlink {
        match fs::metadata(&path) {
            Ok(target) => (false, target.is_dir()),
            Err(_) => (true, false),
        }
    } else {
        (false, false)
    };
    let is_executable = !is_symlink && kind == EntryKind::File && permissions & 0o111 != 0;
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
    let probe = if is_executable
        && (ext.is_empty() || matches!(ext.as_str(), "run" | "bin" | "out" | "elf"))
    {
        probe_executable_content(&path)
    } else {
        ContentProbe::default()
    };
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
        is_executable,
        is_broken_link,
        link_target_is_dir,
        special,
        script: probe.script,
        is_elf: probe.is_elf,
    }
}

/// Reads the first bytes of a file to detect an ELF header or a `#!` interpreter.
pub fn probe_executable_content(path: &Path) -> ContentProbe {
    let Ok(mut file) = fs::File::open(path) else {
        return ContentProbe::default();
    };
    let mut buffer = [0u8; 160];
    let Ok(count) = file.read(&mut buffer) else {
        return ContentProbe::default();
    };
    let bytes = &buffer[..count];
    if bytes.starts_with(b"\x7fELF") {
        return ContentProbe {
            script: None,
            is_elf: true,
        };
    }
    if bytes.starts_with(b"#!") {
        return ContentProbe {
            script: parse_shebang(bytes),
            is_elf: false,
        };
    }
    ContentProbe::default()
}

fn parse_shebang(bytes: &[u8]) -> Option<ScriptKind> {
    let first_line = bytes.split(|&byte| byte == b'\n').next().unwrap_or(bytes);
    let line = std::str::from_utf8(first_line).ok()?.trim();
    let rest = line.strip_prefix("#!")?.trim();
    let mut tokens = rest.split_whitespace();
    let first = tokens.next()?;
    let mut base = interpreter_basename(first);
    if base == "env" {
        base = "";
        for token in tokens {
            if token.starts_with('-') || (token.contains('=') && !token.contains('/')) {
                continue;
            }
            base = interpreter_basename(token);
            break;
        }
    }
    Some(interpreter_kind(base))
}

fn interpreter_basename(command: &str) -> &str {
    let command = command.trim_matches(|c: char| c == '"' || c == '\'');
    command.rsplit('/').next().unwrap_or(command)
}

fn interpreter_kind(base: &str) -> ScriptKind {
    let name = base
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
        .to_ascii_lowercase();
    match name.as_str() {
        "python" | "pypy" => ScriptKind::Python,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" | "fish" | "csh" | "tcsh"
        | "pwsh" | "powershell" => ScriptKind::Shell,
        "node" | "nodejs" | "deno" | "bun" | "ts-node" | "tsx" => ScriptKind::Node,
        "ruby" | "jruby" | "rake" => ScriptKind::Ruby,
        "php" => ScriptKind::Php,
        "perl" => ScriptKind::Perl,
        "lua" | "luajit" => ScriptKind::Lua,
        _ => ScriptKind::Other,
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
    if bytes < 1024 {
        return format!("{bytes} bytes");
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

#[derive(Clone, Copy, Debug, Default)]
pub struct IconInfo<'a> {
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_broken_link: bool,
    pub link_target_is_dir: bool,
    pub special: SpecialKind,
    pub script: Option<ScriptKind>,
    pub is_elf: bool,
    pub is_executable: bool,
    pub name: &'a str,
    pub ext: &'a str,
}

pub fn file_icon(entry: &Entry) -> &'static str {
    file_icon_for(&IconInfo {
        is_dir: entry.is_dir(),
        is_symlink: entry.is_symlink,
        is_broken_link: entry.is_broken_link,
        link_target_is_dir: entry.link_target_is_dir,
        special: entry.special,
        script: entry.script,
        is_elf: entry.is_elf,
        is_executable: entry.is_executable,
        name: entry.name.as_str(),
        ext: entry.ext.as_str(),
    })
}

pub fn file_icon_name(is_dir: bool, is_symlink: bool, ext: &str) -> &'static str {
    file_icon_for(&IconInfo {
        is_dir,
        is_symlink,
        is_broken_link: false,
        link_target_is_dir: false,
        special: SpecialKind::None,
        script: None,
        is_elf: false,
        is_executable: false,
        name: "",
        ext,
    })
}

pub fn file_icon_for(info: &IconInfo<'_>) -> &'static str {
    if info.is_symlink {
        if info.is_broken_link {
            return "file_symlink_broken";
        }
        return if info.link_target_is_dir {
            "folder_symlink"
        } else {
            "file_symlink"
        };
    }
    if info.is_dir {
        return "folder";
    }
    match info.special {
        SpecialKind::BlockDevice => return "file_block_device",
        SpecialKind::CharDevice => return "file_char_device",
        SpecialKind::Socket => return "file_socket",
        SpecialKind::Fifo => return "file_fifo",
        SpecialKind::None => {}
    }
    if let Some(icon) = named_file_icon(info.name) {
        return icon;
    }
    if let Some(script) = info.script {
        return script_icon(script);
    }
    if let Some(icon) = extension_icon(info.ext) {
        return icon;
    }
    if info.is_elf || info.is_executable {
        return "file_exe";
    }
    "file_unknown"
}

fn script_icon(script: ScriptKind) -> &'static str {
    match script {
        ScriptKind::Python => "file_python",
        ScriptKind::Shell => "file_terminal",
        ScriptKind::Node => "file_js",
        ScriptKind::Ruby => "file_ruby",
        ScriptKind::Php => "file_php",
        ScriptKind::Perl => "file_perl",
        ScriptKind::Lua => "file_lua",
        ScriptKind::Other => "file_code",
    }
}

fn name_is_any(name: &str, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|&candidate| name.eq_ignore_ascii_case(candidate))
}

fn name_starts_with_ignore_ascii_case(name: &str, prefix: &str) -> bool {
    name.len() >= prefix.len()
        && name.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn name_matches_prefixes(name: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| {
        if name.len() < prefix.len()
            || !name.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
        {
            return false;
        }
        matches!(
            name.as_bytes().get(prefix.len()).copied(),
            None | Some(b'.' | b'-' | b'_')
        )
    })
}

fn strip_in_suffixes(mut name: &str) -> Option<&str> {
    let mut stripped = false;
    for _ in 0..2 {
        if name.len() >= 3 && name.as_bytes()[name.len() - 3..].eq_ignore_ascii_case(b".in") {
            name = &name[..name.len() - 3];
            stripped = true;
        } else {
            break;
        }
    }
    stripped.then_some(name)
}

fn extension_of(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

fn named_file_icon_direct(name: &str) -> Option<&'static str> {
    if name_is_any(name, &["readme"])
        || name_matches_prefixes(
            name,
            &["contributing", "code_of_conduct", "code-of-conduct"],
        )
    {
        return Some("file_md");
    }
    if name_matches_prefixes(
        name,
        &[
            "license",
            "licence",
            "copying",
            "copyright",
            "notice",
            "unlicense",
        ],
    ) {
        return Some("file_license");
    }
    if name_matches_prefixes(name, &["authors", "contributors", "maintainers"]) {
        return Some("file_authors");
    }
    if name_matches_prefixes(name, &["changelog", "changes", "history"]) {
        return Some("file_changelog");
    }
    if name_matches_prefixes(name, &["news"]) {
        return Some("file_news");
    }
    if name_matches_prefixes(name, &["faq"]) {
        return Some("file_faq");
    }
    if name_matches_prefixes(name, &["hacking"]) {
        return Some("file_hacking");
    }
    if name_matches_prefixes(name, &["thanks", "credits"]) {
        return Some("file_thanks");
    }
    if name_is_any(
        name,
        &[
            "todo",
            "install",
            "version",
            "patches",
            "linguas",
            "potfiles",
            "procfile",
            "description",
            "index",
        ],
    ) {
        return Some("file_txt");
    }
    if name_is_any(name, &["pipfile"]) {
        return Some("file_toml");
    }
    if name_is_any(name, &["jenkinsfile"]) {
        return Some("file_code");
    }
    if name_is_any(
        name,
        &[
            "makefile",
            "gnumakefile",
            "bsdmakefile",
            "kbuild",
            "justfile",
        ],
    ) || name_starts_with_ignore_ascii_case(name, "makefile.")
    {
        return Some("file_makefile");
    }
    if name_is_any(name, &["cmakelists.txt"]) {
        return Some("file_cmake");
    }
    if name_is_any(name, &["meson.build", "meson_options.txt", "meson.options"]) {
        return Some("file_meson");
    }
    if name_is_any(name, &["dockerfile", "containerfile", ".dockerignore"])
        || name_starts_with_ignore_ascii_case(name, "dockerfile.")
        || name_starts_with_ignore_ascii_case(name, "containerfile.")
        || name_starts_with_ignore_ascii_case(name, "docker-compose.")
        || name_is_any(
            name,
            &[
                "docker-compose.yml",
                "docker-compose.yaml",
                "compose.yml",
                "compose.yaml",
            ],
        )
    {
        return Some("file_docker");
    }
    if name_is_any(name, &["cacerts"]) {
        return Some("file_key");
    }
    if name_is_any(
        name,
        &[
            "package-lock.json",
            "npm-shrinkwrap.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lockb",
            "cargo.lock",
            "poetry.lock",
            "pipfile.lock",
            "composer.lock",
            "gemfile.lock",
            "flake.lock",
            "mix.lock",
            "pubspec.lock",
            "podfile.lock",
            "package.resolved",
            "deno.lock",
            "uv.lock",
        ],
    ) {
        return Some("file_lock");
    }
    if name_is_any(
        name,
        &[
            ".gitignore",
            ".gitattributes",
            ".gitmodules",
            ".gitkeep",
            ".gitconfig",
            ".git-blame-ignore-revs",
            ".mailmap",
            "head",
            "codeowners",
            "packed-refs",
        ],
    ) {
        return Some("file_git");
    }
    if name_is_any(name, &[".gitlab-ci.yml", ".gitlab-ci.yaml"]) {
        return Some("file_gitlab");
    }
    if name_is_any(
        name,
        &[
            ".bashrc",
            ".bash_profile",
            ".bash_login",
            ".bash_logout",
            ".bash_aliases",
            ".profile",
            ".zshrc",
            ".zprofile",
            ".zshenv",
            ".zlogin",
            ".zlogout",
            ".kshrc",
            ".cshrc",
            ".tcshrc",
            ".xinitrc",
            ".xprofile",
            ".xsession",
            "pkgbuild",
            "apkbuild",
        ],
    ) {
        return Some("file_terminal");
    }
    if name_matches_prefixes(name, &[".env", ".envrc"]) {
        return Some("file_env");
    }
    if name_is_any(
        name,
        &[
            ".editorconfig",
            ".npmrc",
            ".yarnrc",
            ".prettierrc",
            ".prettierignore",
            ".eslintrc",
            ".eslintignore",
            ".npmignore",
            ".babelrc",
            ".stylelintrc",
            ".swcrc",
            ".htaccess",
            ".inputrc",
            ".vimrc",
            ".nanorc",
            ".clangd",
            "configure",
            "configure.ac",
            "configure.in",
            "config",
            "exclude",
            "hosts",
            "fstab",
            "crontab",
            "sudoers",
            "ssh_config",
            "sshd_config",
        ],
    ) || name_matches_prefixes(name, &[".clang", ".gcc", ".scan"])
    {
        return Some("file_config");
    }
    if name_is_any(
        name,
        &[
            "gemfile",
            "rakefile",
            "vagrantfile",
            "podfile",
            "brewfile",
            "guardfile",
            "capfile",
            "thorfile",
            "berksfile",
            "puppetfile",
            "fastfile",
            "appfile",
        ],
    ) {
        return Some("file_ruby");
    }
    if name_is_any(name, &["go.mod", "go.sum", "go.work", "go.work.sum"]) {
        return Some("file_go");
    }
    None
}

fn named_file_icon(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return None;
    }
    if let Some(icon) = named_file_icon_direct(name) {
        return Some(icon);
    }
    if let Some(stem) = strip_in_suffixes(name) {
        if let Some(icon) = named_file_icon_direct(stem) {
            return Some(icon);
        }
        if let Some(ext) = extension_of(stem) {
            if ext == "policy" {
                return Some("file_xml");
            }
            if let Some(icon) = extension_icon(&ext) {
                return Some(icon);
            }
        }
        return Some("file_template");
    }
    None
}

fn extension_icon(ext: &str) -> Option<&'static str> {
    let icon =
        match ext {
            "pdf" | "xps" | "oxps" => "file_pdf",
            "txt" | "text" | "log" | "rst" | "nfo" | "me" | "asc" | "version" | "po" | "adoc"
            | "asciidoc" | "org" | "wiki" | "textile" | "eml" | "msg" | "mbox" | "ics" | "vcf"
            | "vcard" | "list" | "symbols" | "types" | "sample" | "rev" => "file_txt",
            "md" | "markdown" | "mdx" | "mdown" | "mkd" | "mkdn" | "mdwn" | "rmd" => "file_md",
            "csv" | "tsv" => "file_csv",
            "doc" | "docx" | "docm" | "dot" | "dotx" | "dotm" => "file_doc",
            "xls" | "xlsx" | "xlsm" | "xlsb" | "xlt" | "xltx" | "xltm" | "xlam" => "file_xls",
            "ppt" | "pptx" | "pptm" | "pps" | "ppsx" | "ppsm" | "potx" | "potm" => "file_ppt",
            "odt" | "ott" | "fodt" => "file_odt",
            "ods" | "ots" | "fods" => "file_ods",
            "odp" | "otp" | "fodp" => "file_odp",
            "rtf" => "file_rtf",
            "epub" | "mobi" | "azw" | "azw3" | "fb2" | "djvu" | "chm" => "file_epub",
            "tex" | "latex" | "ltx" | "sty" | "cls" | "bib" | "bbl" | "dtx" | "ins" => "file_tex",
            "tmpl" | "tpl" | "template" | "j2" | "jinja" | "jinja2" | "hbs" | "mustache"
            | "ejs" | "njk" => "file_template",
            "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "gif" | "webp" | "bmp" | "ico" | "tiff"
            | "tif" | "heic" | "heif" | "avif" | "jxl" | "jp2" | "j2k" | "pcx" | "tga" | "qoi"
            | "ppm" | "pgm" | "pbm" | "xpm" | "xbm" | "cur" | "icns" | "dds" | "exr" | "hdr" => {
                "file_image"
            }
            "svg" | "svgz" | "ai" | "eps" | "ps" => "file_svg",
            "psd" | "psb" | "xcf" | "indd" | "kra" | "ora" | "cdr" | "afdesign" | "afphoto"
            | "afpub" | "sketch" | "fig" | "xd" | "odg" | "otg" | "fodg" => "file_psd",
            "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "raf" | "pef"
            | "srw" | "x3f" | "3fr" | "erf" | "kdc" | "mrw" | "nrw" | "rwl" => "file_raw",
            "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "m4b" | "aac" | "wma"
            | "aiff" | "aif" | "alac" | "mid" | "midi" | "amr" | "mka" | "ape" | "aifc" | "caf"
            | "mpc" | "wv" | "ra" | "m4p" | "m3u" | "m3u8" | "pls" | "xspf" | "cue" => "file_audio",
            "mp4" | "m4v" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "f4v" | "mpg"
            | "mpeg" | "mpe" | "m2ts" | "3gp" | "3g2" | "ogv" | "vob" | "divx" | "rm" | "rmvb"
            | "asf" | "mxf" | "mts" | "amv" | "gifv" | "qt" | "y4m" => "file_video",
            "srt" | "vtt" | "ass" | "ssa" | "sub" | "idx" | "sup" | "lrc" | "sbv" | "scc"
            | "smi" | "ttml" | "dfxp" | "sami" | "stl" | "usf" => "file_subtitle",
            "ttf" | "otf" | "ttc" | "otc" | "woff" | "woff2" | "eot" | "pfb" | "pfa" | "bdf"
            | "pcf" | "fon" | "dfont" | "sfd" | "ufo" => "file_font",
            "zip" | "zipx" | "cbz" | "xpi" | "whl" | "egg" => "file_zip",
            "7z" | "cb7" => "file_7z",
            "rar" | "r00" | "cbr" => "file_rar",
            "tar" | "cbt" => "file_tar",
            "gz" | "tgz" | "taz" | "z" => "file_gz",
            "xz" | "txz" => "file_xz",
            "bz2" | "tbz2" | "tbz" | "bz" => "file_bz2",
            "zst" | "tzst" | "zstd" => "file_zst",
            "lz" | "lz4" | "lzma" | "lzo" | "cab" | "cpio" | "arj" | "lha" | "lzh" | "ace"
            | "arc" | "zoo" | "alz" | "gem" | "crate" | "crx" | "vsix" | "nupkg" | "ipa"
            | "snap" | "flatpak" | "pkg" | "mpkg" | "001" | "pack" => "file_archive",
            "deb" | "ddeb" | "udeb" => "file_deb",
            "rpm" | "srpm" => "file_rpm",
            "apk" | "aab" | "xapk" | "apks" => "file_apk",
            "iso" | "udf" => "file_iso",
            "img" | "ima" | "dsk" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow" | "qcow2" | "dmg"
            | "toast" | "nrg" | "mdf" | "mds" | "ccd" | "wim" | "esd" | "squashfs" | "sqfs"
            | "sfs" => "file_img",
            "appimage" => "file_appimage",
            "exe" | "msi" | "msp" | "com" | "bin" | "run" | "out" | "elf" | "so" | "dll"
            | "dylib" | "a" | "lib" | "o" | "obj" | "ko" | "sys" | "drv" | "efi" | "wasm"
            | "msix" | "appx" => "file_exe",
            "desktop" | "lnk" | "url" | "webloc" | "appref-ms" | "directory" => "file_desktop",
            "service" | "socket" | "timer" | "target" | "mount" | "automount" | "path" | "swap"
            | "slice" | "scope" | "device" | "busname" | "network" | "netdev" => "file_service",
            "policy" => "file_policy",
            "torrent" => "file_torrent",
            "py" | "pyw" | "pyc" | "pyo" | "pyi" | "pyd" | "pyx" | "pyz" => "file_python",
            "c" | "h" | "m" | "mm" => "file_c",
            "cpp" | "hpp" | "cc" | "cxx" | "hh" | "hxx" | "c++" | "h++" | "inl" | "ipp" | "tpp"
            | "cu" | "cuh" => "file_cpp",
            "rs" => "file_rust",
            "go" => "file_go",
            "java" | "class" | "jar" | "jmod" | "war" | "ear" => "file_java",
            "kt" | "kts" => "file_kotlin",
            "swift" => "file_swift",
            "dart" => "file_dart",
            "scala" | "sc" => "file_scala",
            "cs" | "csx" => "file_cs",
            "lua" | "luau" => "file_lua",
            "pl" | "pm" | "pod" | "perl" => "file_perl",
            "rb" | "erb" | "rake" | "gemspec" | "ru" => "file_ruby",
            "php" | "phtml" | "php3" | "php4" | "php5" | "php7" | "php8" | "phps" | "phar" => {
                "file_php"
            }
            "js" | "mjs" | "cjs" | "jsx" => "file_js",
            "ts" | "tsx" | "cts" => "file_ts",
            "html" | "htm" | "xhtml" | "shtml" => "file_html",
            "css" | "scss" | "sass" | "less" | "styl" => "file_css",
            "json" | "jsonc" | "json5" | "geojson" | "topojson" | "webmanifest" | "ndjson"
            | "jsonl" | "ipynb" => "file_json",
            "xml" | "xsl" | "xslt" | "xsd" | "dtd" | "plist" | "rss" | "atom" | "opml" | "kml"
            | "gpx" | "xul" | "ui" | "qrc" | "csproj" | "vbproj" | "fsproj" | "xaml" | "pom"
            | "wsdl" | "manifest" | "its" | "loc" | "ent" => "file_xml",
            "yaml" | "yml" => "file_yaml",
            "toml" => "file_toml",
            "ini" | "conf" | "cfg" | "cnf" | "properties" | "prefs" | "rc" | "pc" | "gtkrc"
            | "rules" | "repo" | "sources" | "edn" | "zon" => "file_config",
            "env" => "file_env",
            "lock" | "lockb" | "resolved" | "pem" | "crt" | "cer" | "der" | "key" | "pub"
            | "p12" | "pfx" | "gpg" | "pgp" | "sig" | "kdbx" => "file_lock",
            "jks" | "jceks" | "ks" => "file_key",
            "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" | "tcsh" | "dash" | "ash"
            | "command" | "bat" | "cmd" | "ps1" | "psm1" | "psd1" | "nu" => "file_terminal",
            "sql" | "psql" | "mysql" | "ddl" | "sqlite" | "sqlite3" | "db" | "mdb" | "accdb"
            | "dbf" => "file_sql",
            "cmake" => "file_cmake",
            "mk" | "mak" => "file_makefile",
            "groovy" | "gradle" | "ex" | "exs" | "erl" | "hrl" | "hs" | "lhs" | "ml" | "mli"
            | "clj" | "cljs" | "cljc" | "el" | "vim" | "asm" | "s" | "diff" | "patch" | "r"
            | "jl" | "zig" | "nim" | "v" | "d" | "vue" | "svelte" | "astro" | "elm" | "fs"
            | "fsx" | "fsi" | "pas" | "pp" | "f" | "f90" | "for" | "cob" | "cbl" | "ada"
            | "adb" | "ads" | "tcl" | "awk" | "sed" | "vbs" | "vb" | "eex" | "heex" | "sv"
            | "svh" | "vhdl" | "graphql" | "gql" | "proto" | "thrift" | "sol" | "wat" | "m4"
            | "nix" | "ninja" | "tf" | "tfvars" | "hcl" => "file_code",
            "in" => "file_template",
            _ => return None,
        };
    Some(icon)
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
            is_executable: false,
            is_broken_link: false,
            link_target_is_dir: false,
            special: SpecialKind::None,
            script: None,
            is_elf: false,
        }
    }

    fn icon_for(ext: &str) -> &'static str {
        file_icon_name(false, false, ext)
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
        assert_eq!(format_size(0), "0 bytes");
        assert_eq!(format_size(500), "500 bytes");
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
        assert_eq!(file_icon_name(false, false, "conf"), "file_config");
        assert_eq!(type_label_for(false, "wmv"), "vídeo WMV");
        assert_eq!(file_icon_name(false, false, "wmv"), "file_video");
        assert_eq!(type_label_for(false, "flv"), "vídeo FLV");
        assert_eq!(file_icon_name(false, false, "flv"), "file_video");
        assert_eq!(type_label_for(false, "htm"), "archivo de código");
        assert_eq!(file_icon_name(false, false, "htm"), "file_html");
        assert_eq!(type_label_for(false, "mjs"), "archivo de código");
        assert_eq!(file_icon_name(false, false, "mjs"), "file_js");
        assert_eq!(type_label_for(false, "oga"), "archivo de audio");
        assert_eq!(file_icon_name(false, false, "oga"), "file_audio");
        assert_eq!(type_label_for(false, "tif"), "imagen");
        assert_eq!(file_icon_name(false, false, "tif"), "file_image");
        assert_eq!(type_label_for(false, "tgz"), "archivo comprimido");
        assert_eq!(file_icon_name(false, false, "tgz"), "file_gz");
        assert_eq!(type_label_for(false, "txz"), "archivo comprimido");
        assert_eq!(file_icon_name(false, false, "txz"), "file_xz");
        assert_eq!(type_label_for(false, "tbz2"), "archivo comprimido");
        assert_eq!(file_icon_name(false, false, "tbz2"), "file_bz2");
        assert_eq!(
            type_label_for(false, "appimage"),
            "paquete de aplicación AppImage"
        );
        assert_eq!(file_icon_name(false, false, "appimage"), "file_appimage");
    }

    #[test]
    fn icons_cover_languages_and_code_extensions() {
        for ext in ["py", "pyw", "pyc", "pyo", "pyi", "pyd", "pyx"] {
            assert_eq!(icon_for(ext), "file_python", "{ext}");
        }
        for ext in ["c", "h", "m", "mm"] {
            assert_eq!(icon_for(ext), "file_c", "{ext}");
        }
        for ext in [
            "cpp", "hpp", "cc", "cxx", "hh", "hxx", "c++", "h++", "inl", "ipp", "tpp", "cu", "cuh",
        ] {
            assert_eq!(icon_for(ext), "file_cpp", "{ext}");
        }
        assert_eq!(icon_for("rs"), "file_rust");
        for ext in ["js", "mjs", "cjs", "jsx"] {
            assert_eq!(icon_for(ext), "file_js", "{ext}");
        }
        for ext in ["ts", "tsx", "cts"] {
            assert_eq!(icon_for(ext), "file_ts", "{ext}");
        }
        for ext in ["java", "class", "jar", "jmod", "war", "ear"] {
            assert_eq!(icon_for(ext), "file_java", "{ext}");
        }
        for ext in ["kt", "kts"] {
            assert_eq!(icon_for(ext), "file_kotlin", "{ext}");
        }
        assert_eq!(icon_for("swift"), "file_swift");
        assert_eq!(icon_for("dart"), "file_dart");
        for ext in ["scala", "sc"] {
            assert_eq!(icon_for(ext), "file_scala", "{ext}");
        }
        for ext in ["cs", "csx"] {
            assert_eq!(icon_for(ext), "file_cs", "{ext}");
        }
        assert_eq!(icon_for("go"), "file_go");
        for ext in ["rb", "erb", "rake", "gemspec"] {
            assert_eq!(icon_for(ext), "file_ruby", "{ext}");
        }
        for ext in ["php", "phtml", "php8"] {
            assert_eq!(icon_for(ext), "file_php", "{ext}");
        }
        for ext in ["lua", "luau"] {
            assert_eq!(icon_for(ext), "file_lua", "{ext}");
        }
        for ext in ["pl", "pm", "pod", "perl"] {
            assert_eq!(icon_for(ext), "file_perl", "{ext}");
        }
        for ext in ["html", "htm", "xhtml"] {
            assert_eq!(icon_for(ext), "file_html", "{ext}");
        }
        for ext in ["css", "scss", "sass", "less"] {
            assert_eq!(icon_for(ext), "file_css", "{ext}");
        }
        for ext in ["sh", "bash", "zsh", "fish", "ksh", "ps1", "bat", "cmd"] {
            assert_eq!(icon_for(ext), "file_terminal", "{ext}");
        }
        for ext in [
            "ex", "exs", "eex", "heex", "erl", "hs", "lhs", "ml", "clj", "cljc", "vim", "asm",
            "diff", "patch", "zig", "nim", "vue", "svelte", "astro", "graphql", "gql", "proto",
            "thrift", "sol", "wat", "m4", "nix", "ninja", "tf", "tfvars", "hcl", "vb", "sv",
            "vhdl",
        ] {
            assert_eq!(icon_for(ext), "file_code", "{ext}");
        }
        assert_eq!(icon_for("unknown_ext"), "file_unknown");
    }

    #[test]
    fn icons_cover_config_and_markup_extensions() {
        for ext in ["json", "jsonc", "json5", "geojson", "webmanifest", "ipynb"] {
            assert_eq!(icon_for(ext), "file_json", "{ext}");
        }
        for ext in [
            "xml", "xsl", "xsd", "plist", "rss", "csproj", "its", "loc", "ent",
        ] {
            assert_eq!(icon_for(ext), "file_xml", "{ext}");
        }
        for ext in ["yaml", "yml"] {
            assert_eq!(icon_for(ext), "file_yaml", "{ext}");
        }
        assert_eq!(icon_for("toml"), "file_toml");
        for ext in [
            "ini",
            "conf",
            "cfg",
            "cnf",
            "properties",
            "prefs",
            "rc",
            "pc",
            "gtkrc",
            "rules",
            "repo",
            "sources",
            "edn",
            "zon",
        ] {
            assert_eq!(icon_for(ext), "file_config", "{ext}");
        }
        assert_eq!(icon_for("env"), "file_env");
        for ext in [
            "lock", "lockb", "resolved", "pem", "crt", "cer", "der", "key", "pub", "p12", "pfx",
            "gpg", "pgp", "sig", "kdbx",
        ] {
            assert_eq!(icon_for(ext), "file_lock", "{ext}");
        }
        for ext in ["jks", "jceks", "ks"] {
            assert_eq!(icon_for(ext), "file_key", "{ext}");
        }
        for ext in [
            "in", "tmpl", "tpl", "template", "j2", "jinja2", "hbs", "mustache", "ejs",
        ] {
            assert_eq!(icon_for(ext), "file_template", "{ext}");
        }
        for ext in ["md", "markdown", "mdx", "mdown"] {
            assert_eq!(icon_for(ext), "file_md", "{ext}");
        }
        for ext in [
            "txt", "text", "log", "rst", "nfo", "version", "po", "adoc", "asciidoc", "org", "wiki",
            "textile", "eml", "msg", "mbox", "ics", "vcf", "vcard", "list", "symbols", "types",
        ] {
            assert_eq!(icon_for(ext), "file_txt", "{ext}");
        }
        for ext in ["csv", "tsv"] {
            assert_eq!(icon_for(ext), "file_csv", "{ext}");
        }
        for ext in ["sql", "sqlite", "db", "mdb", "accdb", "dbf"] {
            assert_eq!(icon_for(ext), "file_sql", "{ext}");
        }
        for ext in ["service", "socket", "timer", "mount", "target"] {
            assert_eq!(icon_for(ext), "file_service", "{ext}");
        }
        assert_eq!(icon_for("policy"), "file_policy");
        for ext in ["desktop", "lnk", "url"] {
            assert_eq!(icon_for(ext), "file_desktop", "{ext}");
        }
        assert_eq!(icon_for("torrent"), "file_torrent");
    }

    #[test]
    fn icons_cover_documents_media_and_fonts() {
        for ext in ["doc", "docx", "docm", "dotx"] {
            assert_eq!(icon_for(ext), "file_doc", "{ext}");
        }
        for ext in ["xls", "xlsx", "xlsm", "xlsb"] {
            assert_eq!(icon_for(ext), "file_xls", "{ext}");
        }
        for ext in ["ppt", "pptx", "ppsx"] {
            assert_eq!(icon_for(ext), "file_ppt", "{ext}");
        }
        for ext in ["odt", "ott", "fodt"] {
            assert_eq!(icon_for(ext), "file_odt", "{ext}");
        }
        for ext in ["ods", "ots", "fods"] {
            assert_eq!(icon_for(ext), "file_ods", "{ext}");
        }
        for ext in ["odp", "otp", "fodp"] {
            assert_eq!(icon_for(ext), "file_odp", "{ext}");
        }
        for ext in ["pdf", "xps", "oxps"] {
            assert_eq!(icon_for(ext), "file_pdf", "{ext}");
        }
        assert_eq!(icon_for("rtf"), "file_rtf");
        for ext in ["epub", "mobi", "azw", "azw3", "fb2", "djvu", "chm"] {
            assert_eq!(icon_for(ext), "file_epub", "{ext}");
        }
        for ext in ["tex", "latex", "ltx", "sty", "cls", "bib", "dtx", "ins"] {
            assert_eq!(icon_for(ext), "file_tex", "{ext}");
        }
        for ext in [
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "avif", "ico",
            "cur", "icns", "dds", "exr", "hdr",
        ] {
            assert_eq!(icon_for(ext), "file_image", "{ext}");
        }
        for ext in [
            "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "raf", "pef",
        ] {
            assert_eq!(icon_for(ext), "file_raw", "{ext}");
        }
        for ext in ["svg", "svgz", "ai", "eps"] {
            assert_eq!(icon_for(ext), "file_svg", "{ext}");
        }
        for ext in [
            "psd", "psb", "xcf", "indd", "cdr", "afdesign", "afphoto", "afpub", "sketch", "fig",
            "xd", "odg", "otg", "fodg",
        ] {
            assert_eq!(icon_for(ext), "file_psd", "{ext}");
        }
        for ext in [
            "mp3", "flac", "ogg", "oga", "wav", "m4a", "aac", "opus", "wma", "aifc", "caf", "mpc",
            "wv", "ra", "m4p", "m3u", "m3u8", "pls", "xspf", "cue",
        ] {
            assert_eq!(icon_for(ext), "file_audio", "{ext}");
        }
        for ext in [
            "mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "mpg", "m2ts", "mts", "amv", "gifv",
            "qt", "y4m",
        ] {
            assert_eq!(icon_for(ext), "file_video", "{ext}");
        }
        for ext in [
            "srt", "vtt", "ass", "ssa", "sub", "lrc", "sami", "stl", "usf",
        ] {
            assert_eq!(icon_for(ext), "file_subtitle", "{ext}");
        }
        for ext in [
            "ttf", "otf", "ttc", "woff", "woff2", "eot", "dfont", "sfd", "ufo",
        ] {
            assert_eq!(icon_for(ext), "file_font", "{ext}");
        }
    }

    #[test]
    fn icons_cover_archives_packages_and_disks() {
        for ext in ["zip", "zipx", "cbz", "whl"] {
            assert_eq!(icon_for(ext), "file_zip", "{ext}");
        }
        for ext in ["7z", "cb7"] {
            assert_eq!(icon_for(ext), "file_7z", "{ext}");
        }
        for ext in ["rar", "r00", "cbr"] {
            assert_eq!(icon_for(ext), "file_rar", "{ext}");
        }
        for ext in ["tar", "cbt"] {
            assert_eq!(icon_for(ext), "file_tar", "{ext}");
        }
        for ext in ["gz", "tgz", "taz"] {
            assert_eq!(icon_for(ext), "file_gz", "{ext}");
        }
        for ext in ["xz", "txz"] {
            assert_eq!(icon_for(ext), "file_xz", "{ext}");
        }
        for ext in ["bz2", "tbz2", "tbz"] {
            assert_eq!(icon_for(ext), "file_bz2", "{ext}");
        }
        for ext in ["zst", "tzst", "zstd"] {
            assert_eq!(icon_for(ext), "file_zst", "{ext}");
        }
        for ext in [
            "lz4", "lzma", "cab", "cpio", "gem", "crate", "crx", "vsix", "nupkg", "ipa", "snap",
            "flatpak", "pkg", "mpkg", "001", "pack",
        ] {
            assert_eq!(icon_for(ext), "file_archive", "{ext}");
        }
        for ext in ["deb", "ddeb", "udeb"] {
            assert_eq!(icon_for(ext), "file_deb", "{ext}");
        }
        for ext in ["rpm", "srpm"] {
            assert_eq!(icon_for(ext), "file_rpm", "{ext}");
        }
        for ext in ["apk", "aab", "xapk"] {
            assert_eq!(icon_for(ext), "file_apk", "{ext}");
        }
        for ext in ["iso", "udf"] {
            assert_eq!(icon_for(ext), "file_iso", "{ext}");
        }
        for ext in [
            "img", "ima", "vhd", "vmdk", "qcow2", "dmg", "nrg", "mdf", "mds", "ccd", "wim", "esd",
            "squashfs", "sqfs", "sfs",
        ] {
            assert_eq!(icon_for(ext), "file_img", "{ext}");
        }
        assert_eq!(icon_for("appimage"), "file_appimage");
        for ext in [
            "exe", "msi", "bin", "run", "out", "elf", "so", "dll", "o", "wasm", "msix", "appx",
        ] {
            assert_eq!(icon_for(ext), "file_exe", "{ext}");
        }
    }

    #[test]
    fn named_files_get_distinct_icons() {
        let cases = [
            ("README", "file_md"),
            ("README.md", "file_md"),
            ("LICENSE", "file_license"),
            ("LICENSE-MIT", "file_license"),
            ("COPYING", "file_license"),
            ("COPYING.LIB", "file_license"),
            ("AUTHORS", "file_authors"),
            ("CHANGELOG", "file_changelog"),
            ("ChangeLog.gio-migration", "file_changelog"),
            ("NEWS", "file_news"),
            ("FAQ", "file_faq"),
            ("HACKING", "file_hacking"),
            ("THANKS", "file_thanks"),
            ("TODO", "file_txt"),
            ("Makefile", "file_makefile"),
            ("GNUmakefile", "file_makefile"),
            ("Makefile.in", "file_makefile"),
            ("CMakeLists.txt", "file_cmake"),
            ("meson.build", "file_meson"),
            ("meson_options.txt", "file_meson"),
            ("Dockerfile", "file_docker"),
            ("Containerfile", "file_docker"),
            (".dockerignore", "file_docker"),
            (".gitignore", "file_git"),
            (".gitattributes", "file_git"),
            (".gitconfig", "file_git"),
            (".git-blame-ignore-revs", "file_git"),
            (".gitlab-ci.yml", "file_gitlab"),
            (".bashrc", "file_terminal"),
            (".zshrc", "file_terminal"),
            (".profile", "file_terminal"),
            (".env", "file_env"),
            (".env.local", "file_env"),
            (".envrc", "file_env"),
            (".editorconfig", "file_config"),
            (".npmrc", "file_config"),
            (".clang-format", "file_config"),
            (".clang-tidy", "file_config"),
            (".gcc-analyzer-false-positives", "file_config"),
            (".scan-build-false-positives", "file_config"),
            ("configure.ac", "file_config"),
            ("hosts", "file_config"),
            ("Gemfile", "file_ruby"),
            ("Rakefile", "file_ruby"),
            ("go.mod", "file_go"),
            ("go.sum", "file_go"),
            ("Cargo.lock", "file_lock"),
            ("cacerts", "file_key"),
            ("package-lock.json", "file_lock"),
            ("yarn.lock", "file_lock"),
            ("poetry.lock", "file_lock"),
            ("Cargo.toml", "file_toml"),
            ("package.json", "file_json"),
            ("main.py", "file_python"),
            ("ori.version", "file_txt"),
            ("org.xfce.FileManager.service.in", "file_service"),
            ("org.xfce.Thunar.FileManager1.service.in", "file_service"),
            ("org.xfce.Thunar.service.in", "file_service"),
            ("thunar.service.in", "file_service"),
            ("org.xfce.thunar.appdata.xml.in", "file_xml"),
            ("org.xfce.thunar.policy.in.in", "file_xml"),
            ("org.xfce.thunar.policy.in", "file_xml"),
            ("thunar.desktop.in", "file_desktop"),
            ("thunar-bulk-rename.desktop.in", "file_desktop"),
            ("thunar-sendto-email.desktop.in.in", "file_desktop"),
            ("xfce-revision.h.in", "file_c"),
            ("thunarx-config.h.in", "file_c"),
            ("thunarx-3.pc.in", "file_config"),
            ("gtkdocentities.ent.in", "file_xml"),
            ("thunarx-docs.xml.in", "file_xml"),
            ("unknown.in", "file_template"),
            ("Pipfile", "file_toml"),
            ("Jenkinsfile", "file_code"),
            ("CODEOWNERS", "file_git"),
            ("APKBUILD", "file_terminal"),
            ("CONTRIBUTING.md", "file_md"),
            ("CODE_OF_CONDUCT.md", "file_md"),
            ("docker-compose.override.yml", "file_docker"),
            ("LINGUAS", "file_txt"),
            ("POTFILES", "file_txt"),
            ("README.gtkrc", "file_config"),
            ("xfce.its", "file_xml"),
            ("xfce.loc", "file_xml"),
            ("thunar-marshal.list", "file_txt"),
            ("thunarx.symbols", "file_txt"),
            ("thunarx.types", "file_txt"),
            ("am.po", "file_txt"),
        ];
        for (name, expected) in cases {
            let ext = Path::new(name)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let item = entry(name, EntryKind::File, 1, ext.as_str());
            assert_eq!(file_icon(&item), expected, "{name}");
        }
    }

    #[test]
    fn thunar_and_local_bin_icon_mapping_has_no_generic_fallbacks() {
        let thunar_cases = [
            ("org.xfce.thunar.policy.in.in", "file_xml"),
            ("org.xfce.thunar.appdata.xml.in", "file_xml"),
            ("org.xfce.Thunar.service.in", "file_service"),
            ("thunar.service.in", "file_service"),
            ("org.xfce.FileManager.service.in", "file_service"),
            ("org.xfce.Thunar.FileManager1.service.in", "file_service"),
            ("xfce-revision.h.in", "file_c"),
            ("thunar.desktop.in", "file_desktop"),
            ("thunar-bulk-rename.desktop.in", "file_desktop"),
            ("thunar-settings.desktop.in", "file_desktop"),
            ("thunar-tpa.desktop.in", "file_desktop"),
            ("AUTHORS", "file_authors"),
            ("COPYING", "file_license"),
            ("COPYING.LIB", "file_license"),
            ("ChangeLog.gio-migration", "file_changelog"),
            ("NEWS", "file_news"),
            ("FAQ", "file_faq"),
            ("HACKING", "file_hacking"),
            ("THANKS", "file_thanks"),
            (".clang-format", "file_config"),
            (".gcc-analyzer-false-positives", "file_config"),
            (".scan-build-false-positives", "file_config"),
            (".git-blame-ignore-revs", "file_git"),
            (".gitlab-ci.yml", "file_gitlab"),
            ("meson.build", "file_meson"),
            ("meson_options.txt", "file_meson"),
            ("thunar-marshal.list", "file_txt"),
            ("thunarx.symbols", "file_txt"),
            ("thunarx.types", "file_txt"),
            ("README.gtkrc", "file_config"),
            ("xfce.its", "file_xml"),
            ("xfce.loc", "file_xml"),
            ("LINGUAS", "file_txt"),
            ("POTFILES", "file_txt"),
            ("am.po", "file_txt"),
            ("gtkdocentities.ent.in", "file_xml"),
            ("thunarx-3.pc.in", "file_config"),
            ("thunar-uca/uca.xml.in", "file_xml"),
            ("thunar-uca-editor.ui", "file_xml"),
            ("org.xfce.thunar.png", "file_image"),
            ("org.xfce.thunar.svg", "file_svg"),
            ("nautilus-bulk-rename.py", "file_python"),
            ("README.md", "file_md"),
            ("Default.md", "file_md"),
        ];
        for (name, expected) in thunar_cases {
            let ext = Path::new(name)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let item = entry(name, EntryKind::File, 1, ext.as_str());
            assert_eq!(file_icon(&item), expected, "{name}");
            assert_ne!(file_icon(&item), "file_unknown", "{name}");
        }
        let shell_tool = IconInfo {
            script: Some(ScriptKind::Shell),
            is_executable: true,
            name: "thunar-settings",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&shell_tool), "file_terminal");
        let python_tool = IconInfo {
            script: Some(ScriptKind::Python),
            is_executable: true,
            name: "f2py",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&python_tool), "file_python");
        let elf_tool = IconInfo {
            is_elf: true,
            is_executable: true,
            name: "file-manager",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&elf_tool), "file_exe");
        let shell_script = IconInfo {
            name: "play-clipboard.sh",
            ext: "sh",
            is_executable: true,
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&shell_script), "file_terminal");
        let version_file = IconInfo {
            name: "ori.version",
            ext: "version",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&version_file), "file_txt");
        let valid_link = IconInfo {
            is_symlink: true,
            name: "yt-dlp",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&valid_link), "file_symlink");
        let broken_link = IconInfo {
            is_symlink: true,
            is_broken_link: true,
            name: "deno",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&broken_link), "file_symlink_broken");
        let generic = IconInfo {
            name: "something",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&generic), "file_unknown");
    }

    #[test]
    fn file_icon_names_have_registered_assets() {
        let names = [
            "file_7z",
            "file_apk",
            "file_appimage",
            "file_archive",
            "file_audio",
            "file_authors",
            "file_block_device",
            "file_bz2",
            "file_c",
            "file_changelog",
            "file_char_device",
            "file_cmake",
            "file_code",
            "file_config",
            "file_cpp",
            "file_cs",
            "file_css",
            "file_csv",
            "file_dart",
            "file_deb",
            "file_desktop",
            "file_doc",
            "file_docker",
            "file_env",
            "file_epub",
            "file_exe",
            "file_faq",
            "file_fifo",
            "file_font",
            "file_git",
            "file_gitlab",
            "file_go",
            "file_gz",
            "file_hacking",
            "file_html",
            "file_image",
            "file_img",
            "file_iso",
            "file_java",
            "file_js",
            "file_json",
            "file_key",
            "file_kotlin",
            "file_license",
            "file_lock",
            "file_lua",
            "file_makefile",
            "file_md",
            "file_meson",
            "file_news",
            "file_odp",
            "file_ods",
            "file_odt",
            "file_pdf",
            "file_perl",
            "file_php",
            "file_policy",
            "file_ppt",
            "file_psd",
            "file_python",
            "file_rar",
            "file_raw",
            "file_rpm",
            "file_rtf",
            "file_ruby",
            "file_rust",
            "file_scala",
            "file_service",
            "file_socket",
            "file_sql",
            "file_subtitle",
            "file_svg",
            "file_swift",
            "file_symlink",
            "file_symlink_broken",
            "file_tar",
            "file_template",
            "file_terminal",
            "file_tex",
            "file_thanks",
            "file_toml",
            "file_torrent",
            "file_txt",
            "file_ts",
            "file_unknown",
            "file_video",
            "file_xls",
            "file_xml",
            "file_xz",
            "file_yaml",
            "file_zip",
            "file_zst",
            "folder",
            "folder_symlink",
        ];
        for name in names {
            let path = format!("icons/{name}.svg");
            assert!(
                crate::assets::icon_bytes(path.as_str()).is_some(),
                "missing asset for {name}"
            );
        }
    }

    #[test]
    fn icon_info_flags_choose_symlink_and_executable_icons() {
        let folder = IconInfo {
            is_dir: true,
            name: "docs",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&folder), "folder");
        let folder_with_ext = IconInfo {
            is_dir: true,
            name: "folder.pdf",
            ext: "pdf",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&folder_with_ext), "folder");
        let symlink = IconInfo {
            is_symlink: true,
            name: "link",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&symlink), "file_symlink");
        let dir_link = IconInfo {
            is_symlink: true,
            link_target_is_dir: true,
            name: "link",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&dir_link), "folder_symlink");
        let broken = IconInfo {
            is_symlink: true,
            is_broken_link: true,
            name: "link",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&broken), "file_symlink_broken");
        let exec = IconInfo {
            is_executable: true,
            name: "tool",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&exec), "file_exe");
        let elf = IconInfo {
            is_elf: true,
            name: "tool",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&elf), "file_exe");
        let script = IconInfo {
            script: Some(ScriptKind::Python),
            is_executable: true,
            name: "tool",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&script), "file_python");
        let shell = IconInfo {
            script: Some(ScriptKind::Shell),
            is_executable: true,
            name: "tool",
            ..IconInfo::default()
        };
        assert_eq!(file_icon_for(&shell), "file_terminal");
        assert_eq!(file_icon_name(false, true, "txt"), "file_symlink");
        assert_eq!(file_icon_name(true, true, ""), "file_symlink");
    }

    #[test]
    fn shebang_scripts_and_elf_executables_get_distinct_icons() {
        let dir = std::env::temp_dir().join(format!("fm-fs-scripts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cases = [
            (
                "tool",
                "#!/usr/bin/env python3\nprint('hi')\n",
                ScriptKind::Python,
                "file_python",
            ),
            (
                "py312",
                "#!/usr/bin/python3.12 -u\n",
                ScriptKind::Python,
                "file_python",
            ),
            (
                "runme",
                "#!/bin/bash\necho hi\n",
                ScriptKind::Shell,
                "file_terminal",
            ),
            (
                "envsh",
                "#!/usr/bin/env -S bash -e\n",
                ScriptKind::Shell,
                "file_terminal",
            ),
            (
                "crlf",
                "#!/bin/zsh\r\necho hi\r\n",
                ScriptKind::Shell,
                "file_terminal",
            ),
            ("js", "#!/usr/bin/env node\n", ScriptKind::Node, "file_js"),
            (
                "gem",
                "#!/usr/bin/env ruby\n",
                ScriptKind::Ruby,
                "file_ruby",
            ),
            ("web", "#!/usr/bin/env php\n", ScriptKind::Php, "file_php"),
            (
                "perl",
                "#!/usr/bin/perl -w\n",
                ScriptKind::Perl,
                "file_perl",
            ),
            (
                "lua",
                "#!/usr/bin/env lua5.4\n",
                ScriptKind::Lua,
                "file_lua",
            ),
            (
                "unknown",
                "#!/usr/bin/awk -f\n",
                ScriptKind::Other,
                "file_code",
            ),
            (
                "bare_env",
                "#!/usr/bin/env\n",
                ScriptKind::Other,
                "file_code",
            ),
        ];
        for (name, content, script, icon) in cases {
            let path = dir.join(name);
            fs::write(&path, content).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            let item = entry_for(path, name.into(), String::new());
            assert!(item.is_executable, "{name}");
            assert_eq!(item.script, Some(script), "{name}");
            assert!(!item.is_elf, "{name}");
            assert_eq!(file_icon(&item), icon, "{name}");
        }
        let elf = dir.join("binary");
        fs::write(&elf, b"\x7fELF\x02\x01\x01\x00rest").unwrap();
        fs::set_permissions(&elf, fs::Permissions::from_mode(0o755)).unwrap();
        let item = entry_for(elf, "binary".into(), String::new());
        assert!(item.is_executable);
        assert!(item.is_elf);
        assert_eq!(item.script, None);
        assert_eq!(file_icon(&item), "file_exe");

        let shell_run = dir.join("installer.run");
        fs::write(&shell_run, b"#!/bin/sh\necho installing\n").unwrap();
        fs::set_permissions(&shell_run, fs::Permissions::from_mode(0o755)).unwrap();
        let item = entry_for(shell_run, "installer.run".into(), String::new());
        assert_eq!(item.script, Some(ScriptKind::Shell));
        assert_eq!(file_icon(&item), "file_terminal");

        let elf_run = dir.join("installer2.run");
        fs::write(&elf_run, b"\x7fELF\x02\x01\x01\x00rest").unwrap();
        fs::set_permissions(&elf_run, fs::Permissions::from_mode(0o755)).unwrap();
        let item = entry_for(elf_run, "installer2.run".into(), String::new());
        assert!(item.is_elf);
        assert_eq!(file_icon(&item), "file_exe");

        let plain = dir.join("plain");
        fs::write(&plain, b"hola").unwrap();
        let item = entry_for(plain, "plain".into(), String::new());
        assert!(!item.is_executable);
        assert_eq!(item.script, None);
        assert_eq!(file_icon(&item), "file_unknown");

        let script_no_ext = dir.join("not_executable_script");
        fs::write(&script_no_ext, b"#!/bin/sh\n").unwrap();
        let item = entry_for(script_no_ext, "not_executable_script".into(), String::new());
        assert!(!item.is_executable);
        assert_eq!(item.script, None);
        assert_eq!(file_icon(&item), "file_unknown");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symlinks_get_valid_broken_and_folder_icons() {
        let dir = std::env::temp_dir().join(format!("fm-fs-symlink-icons-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::write(dir.join("target/file.txt"), b"hola").unwrap();
        std::os::unix::fs::symlink(dir.join("target/file.txt"), dir.join("link_file")).unwrap();
        std::os::unix::fs::symlink(dir.join("target"), dir.join("link_dir")).unwrap();
        std::os::unix::fs::symlink(dir.join("missing"), dir.join("link_broken")).unwrap();
        let entries = list_dir(&dir).unwrap();
        let file_link = entries.iter().find(|e| e.name == "link_file").unwrap();
        assert!(file_link.is_symlink);
        assert!(!file_link.is_broken_link);
        assert!(!file_link.link_target_is_dir);
        assert_eq!(file_icon(file_link), "file_symlink");
        let dir_link = entries.iter().find(|e| e.name == "link_dir").unwrap();
        assert!(dir_link.is_symlink);
        assert!(!dir_link.is_broken_link);
        assert!(dir_link.link_target_is_dir);
        assert_eq!(file_icon(dir_link), "folder_symlink");
        let broken = entries.iter().find(|e| e.name == "link_broken").unwrap();
        assert!(broken.is_symlink);
        assert!(broken.is_broken_link);
        assert!(!broken.link_target_is_dir);
        assert_eq!(file_icon(broken), "file_symlink_broken");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn special_file_types_get_distinct_icons() {
        let special_cases = [
            (SpecialKind::BlockDevice, "file_block_device"),
            (SpecialKind::CharDevice, "file_char_device"),
            (SpecialKind::Socket, "file_socket"),
            (SpecialKind::Fifo, "file_fifo"),
        ];
        for (special, icon) in special_cases {
            let info = IconInfo {
                special,
                name: "dev",
                ..IconInfo::default()
            };
            assert_eq!(file_icon_for(&info), icon);
        }
        let dir = std::env::temp_dir().join(format!("fm-fs-special-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("pipe");
        let fifo_c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        let result = unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) };
        assert_eq!(result, 0);
        let socket = dir.join("sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let entries = list_dir(&dir).unwrap();
        let fifo_entry = entries.iter().find(|e| e.name == "pipe").unwrap();
        assert_eq!(fifo_entry.special, SpecialKind::Fifo);
        assert_eq!(fifo_entry.kind, EntryKind::Other);
        assert!(!fifo_entry.is_dir());
        assert_eq!(file_icon(fifo_entry), "file_fifo");
        let socket_entry = entries.iter().find(|e| e.name == "sock").unwrap();
        assert_eq!(socket_entry.special, SpecialKind::Socket);
        assert_eq!(file_icon(socket_entry), "file_socket");
        drop(listener);
        let _ = fs::remove_dir_all(&dir);
    }
}
