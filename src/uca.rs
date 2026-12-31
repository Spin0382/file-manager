use crate::search;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UcaTypes {
    pub directories: bool,
    pub audio: bool,
    pub image: bool,
    pub other: bool,
    pub text: bool,
    pub video: bool,
}

impl UcaTypes {
    pub fn any(self) -> bool {
        self.directories || self.audio || self.image || self.other || self.text || self.video
    }

    fn allows(self, class: FileClass) -> bool {
        match class {
            FileClass::Directory => self.directories,
            FileClass::Audio => self.audio,
            FileClass::Image => self.image,
            FileClass::Text => self.text,
            FileClass::Video => self.video,
            FileClass::Other => self.other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileClass {
    Directory,
    Audio,
    Image,
    Text,
    Video,
    Other,
}

impl FileClass {
    pub fn from_path(path: &Path) -> Self {
        if std::fs::metadata(path)
            .map(|meta| meta.is_dir())
            .unwrap_or(false)
        {
            return FileClass::Directory;
        }
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "mp3" | "flac" | "ogg" | "oga" | "wav" | "m4a" | "aac" | "opus" | "wma" | "mid"
            | "midi" => FileClass::Audio,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tiff" | "tif"
            | "heic" | "raw" | "psd" => FileClass::Image,
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg"
            | "3gp" | "ogv" => FileClass::Video,
            "txt" | "md" | "rs" | "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "json" | "toml"
            | "yaml" | "yml" | "xml" | "html" | "htm" | "css" | "csv" | "sh" | "bash" | "zsh"
            | "conf" | "cfg" | "ini" | "log" | "c" | "h" | "cpp" | "hpp" | "java" | "kt" | "go"
            | "rb" | "php" | "sql" | "lua" | "swift" | "dart" | "desktop" | "rtf" | "tex" => {
                FileClass::Text
            }
            _ => FileClass::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UcaFile {
    pub path: PathBuf,
    pub name: String,
    pub class: FileClass,
}

impl UcaFile {
    pub fn from_path(path: &Path) -> Self {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Self {
            path: path.to_path_buf(),
            name,
            class: FileClass::from_path(path),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UcaAction {
    pub name: String,
    pub submenu: String,
    pub unique_id: String,
    pub icon: String,
    pub command: String,
    pub description: String,
    pub range: String,
    pub patterns: Vec<String>,
    pub types: UcaTypes,
}

impl UcaAction {
    pub fn allows_multiple(&self) -> bool {
        ["%F", "%D", "%N", "%U"]
            .iter()
            .any(|token| self.command.contains(token))
    }

    pub fn matches_files(&self, files: &[UcaFile]) -> bool {
        if files.is_empty() || !self.types.any() {
            return false;
        }
        if !self.allows_multiple() && files.len() > 1 {
            return false;
        }
        if let Some((lower, upper)) = parse_range(&self.range)
            && (files.len() < lower || files.len() > upper)
        {
            return false;
        }
        files.iter().all(|file| {
            self.types.allows(file.class)
                && (self.patterns.is_empty()
                    || self
                        .patterns
                        .iter()
                        .any(|pattern| search::wildcard_match(&file.name, pattern)))
        })
    }
}

fn parse_range(range: &str) -> Option<(usize, usize)> {
    let range = range.trim();
    if range.is_empty() {
        return None;
    }
    let (lower, upper) = range.split_once('-')?;
    Some((lower.trim().parse().ok()?, upper.trim().parse().ok()?))
}

pub fn uca_path() -> Option<PathBuf> {
    let home = crate::places::home_dir();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let path = config.join("Thunar").join("uca.xml");
    path.is_file().then_some(path)
}

pub fn load_actions() -> Vec<UcaAction> {
    let Some(path) = uca_path() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_uca_xml(&content)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldKind {
    Name,
    Submenu,
    UniqueId,
    Icon,
    Command,
    Patterns,
    Range,
    Description,
}

impl FieldKind {
    fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "name" => Some(FieldKind::Name),
            "submenu" => Some(FieldKind::Submenu),
            "unique-id" => Some(FieldKind::UniqueId),
            "icon" => Some(FieldKind::Icon),
            "command" => Some(FieldKind::Command),
            "patterns" => Some(FieldKind::Patterns),
            "range" => Some(FieldKind::Range),
            "description" => Some(FieldKind::Description),
            _ => None,
        }
    }
}

#[derive(Default)]
struct ActionBuilder {
    name: String,
    name_priority: u8,
    description: String,
    description_priority: u8,
    submenu: String,
    unique_id: String,
    icon: String,
    command: String,
    patterns: Vec<String>,
    range: String,
    types: UcaTypes,
}

impl ActionBuilder {
    fn build(self) -> Option<UcaAction> {
        let name = self.name.trim().to_string();
        let command = self.command.trim().to_string();
        if name.is_empty() || command.is_empty() {
            return None;
        }
        let patterns = if self.patterns.is_empty() {
            vec!["*".to_string()]
        } else {
            self.patterns
        };
        Some(UcaAction {
            name,
            submenu: self.submenu.trim().to_string(),
            unique_id: self.unique_id.trim().to_string(),
            icon: self.icon.trim().to_string(),
            command,
            description: self.description.trim().to_string(),
            range: self.range.trim().to_string(),
            patterns,
            types: self.types,
        })
    }
}

fn locale_priority(lang: Option<&str>) -> u8 {
    match lang {
        Some(lang) if lang.to_ascii_lowercase().starts_with("es") => 3,
        None => 2,
        Some(_) => 1,
    }
}

fn parse_patterns(text: &str) -> Vec<String> {
    text.split(';')
        .map(|pattern| pattern.trim().to_string())
        .filter(|pattern| !pattern.is_empty())
        .collect()
}

fn finalize_field(builder: &mut ActionBuilder, kind: FieldKind, lang: Option<&str>, text: String) {
    match kind {
        FieldKind::Name => {
            let priority = locale_priority(lang);
            if priority > builder.name_priority {
                builder.name = text.trim().to_string();
                builder.name_priority = priority;
            }
        }
        FieldKind::Description => {
            let priority = locale_priority(lang);
            if priority > builder.description_priority {
                builder.description = text.trim().to_string();
                builder.description_priority = priority;
            }
        }
        FieldKind::Submenu => builder.submenu = text.trim().to_string(),
        FieldKind::UniqueId => builder.unique_id = text.trim().to_string(),
        FieldKind::Icon => builder.icon = text.trim().to_string(),
        FieldKind::Command => builder.command = text.trim().to_string(),
        FieldKind::Patterns => builder.patterns = parse_patterns(&text),
        FieldKind::Range => builder.range = text.trim().to_string(),
    }
}

fn attr_value(attrs: &str, key: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let key_lower = key.to_ascii_lowercase();
    let pos = lower.find(&key_lower)?;
    let after_key = &attrs[pos + key.len()..];
    let eq = after_key.find('=')?;
    let after_eq = after_key[eq + 1..].trim_start();
    let quote = after_eq.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &after_eq[1..];
    let end = rest.find(quote)?;
    Some(decode_entities(&rest[..end]))
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        if input.as_bytes()[i] == b'&'
            && let Some(rel) = input[i..].find(';')
        {
            let entity = &input[i + 1..i + rel];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                i += rel + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn parse_uca_xml(content: &str) -> Vec<UcaAction> {
    let bytes = content.as_bytes();
    let mut actions = Vec::new();
    let mut current: Option<ActionBuilder> = None;
    let mut field: Option<(FieldKind, Option<String>, String)> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &content[i..];
            if let Some(after) = rest.strip_prefix("<!--") {
                let Some(end) = after.find("-->") else {
                    break;
                };
                i += "<!--".len() + end + "-->".len();
                continue;
            }
            if let Some(after) = rest.strip_prefix("<?") {
                let Some(end) = after.find("?>") else {
                    break;
                };
                i += "<?".len() + end + "?>".len();
                continue;
            }
            if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let Some(end) = after.find("]]>") else {
                    break;
                };
                if let Some((_, _, buffer)) = field.as_mut() {
                    buffer.push_str(&after[..end]);
                }
                i += "<![CDATA[".len() + end + "]]>".len();
                continue;
            }
            if rest.starts_with("<!") {
                i += 2;
                let mut bracket_depth = 0i32;
                let mut quote: Option<u8> = None;
                while i < bytes.len() {
                    let byte = bytes[i];
                    if let Some(q) = quote {
                        if byte == q {
                            quote = None;
                        }
                    } else if byte == b'"' || byte == b'\'' {
                        quote = Some(byte);
                    } else if byte == b'[' {
                        bracket_depth += 1;
                    } else if byte == b']' {
                        bracket_depth -= 1;
                    } else if byte == b'>' && bracket_depth <= 0 {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            let start = i + 1;
            let mut j = start;
            let mut quote: Option<u8> = None;
            while j < bytes.len() {
                let byte = bytes[j];
                if let Some(q) = quote {
                    if byte == q {
                        quote = None;
                    }
                } else if byte == b'"' || byte == b'\'' {
                    quote = Some(byte);
                } else if byte == b'>' {
                    break;
                }
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            let raw_tag = content[start..j].trim();
            i = j + 1;
            if let Some(close_name) = raw_tag.strip_prefix('/') {
                let close_name = close_name.trim();
                if let Some((kind, lang, text)) = field.take()
                    && let Some(builder) = current.as_mut()
                {
                    finalize_field(builder, kind, lang.as_deref(), decode_entities(&text));
                }
                if close_name.eq_ignore_ascii_case("action")
                    && let Some(builder) = current.take()
                    && let Some(action) = builder.build()
                {
                    actions.push(action);
                }
                continue;
            }
            let self_closing = raw_tag.ends_with('/');
            let tag_body = if self_closing {
                raw_tag[..raw_tag.len() - 1].trim_end()
            } else {
                raw_tag
            };
            let mut parts = tag_body.splitn(2, char::is_whitespace);
            let tag = parts.next().unwrap_or("");
            let attrs = parts.next().unwrap_or("");
            match tag {
                "action" => {
                    current = Some(ActionBuilder::default());
                    field = None;
                }
                "name" | "submenu" | "unique-id" | "icon" | "command" | "patterns" | "range"
                | "description" => {
                    if let Some(kind) = FieldKind::from_tag(tag)
                        && current.is_some()
                    {
                        let lang = if matches!(kind, FieldKind::Name | FieldKind::Description) {
                            attr_value(attrs, "xml:lang")
                        } else {
                            None
                        };
                        if self_closing {
                            if let Some(builder) = current.as_mut() {
                                finalize_field(builder, kind, lang.as_deref(), String::new());
                            }
                        } else {
                            field = Some((kind, lang, String::new()));
                        }
                    }
                }
                "directories" | "audio-files" | "image-files" | "other-files" | "text-files"
                | "video-files" => {
                    if let Some(builder) = current.as_mut() {
                        match tag {
                            "directories" => builder.types.directories = true,
                            "audio-files" => builder.types.audio = true,
                            "image-files" => builder.types.image = true,
                            "other-files" => builder.types.other = true,
                            "text-files" => builder.types.text = true,
                            "video-files" => builder.types.video = true,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b'<' {
            i += 1;
        }
        if let Some((_, _, buffer)) = field.as_mut() {
            buffer.push_str(&content[start..i]);
        }
    }
    actions
}

fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::from("file://");
    for byte in raw.as_bytes() {
        if *byte == b'/'
            || byte.is_ascii_alphanumeric()
            || matches!(*byte, b'-' | b'.' | b'_' | b'~')
        {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn expand_command(command: &str, files: &[PathBuf]) -> String {
    let paths: Vec<String> = files
        .iter()
        .map(|path| shell_quote(&path.to_string_lossy()))
        .collect();
    let uris: Vec<String> = files
        .iter()
        .map(|path| shell_quote(&path_to_uri(path)))
        .collect();
    let dirs: Vec<String> = files
        .iter()
        .map(|path| {
            shell_quote(
                &path
                    .parent()
                    .unwrap_or_else(|| Path::new("/"))
                    .to_string_lossy(),
            )
        })
        .collect();
    let names: Vec<String> = files
        .iter()
        .map(|path| {
            shell_quote(
                &path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        })
        .collect();
    let mut out = String::with_capacity(command.len() + 64);
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let Some(code) = chars.next() else {
            out.push('%');
            break;
        };
        match code {
            '%' => out.push('%'),
            'f' => out.push_str(paths.first().map(String::as_str).unwrap_or("")),
            'F' => out.push_str(&paths.join(" ")),
            'u' => out.push_str(uris.first().map(String::as_str).unwrap_or("")),
            'U' => out.push_str(&uris.join(" ")),
            'd' => out.push_str(dirs.first().map(String::as_str).unwrap_or("")),
            'D' => out.push_str(&dirs.join(" ")),
            'n' => out.push_str(names.first().map(String::as_str).unwrap_or("")),
            'N' => out.push_str(&names.join(" ")),
            _ => {
                out.push('%');
                out.push(code);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE actions [
  <!ELEMENT actions (action)+>
]>
<!-- comentario -->
<actions>
  <action>
    <icon>utilities-terminal</icon>
    <patterns>*.txt; *.md</patterns>
    <name>Open &amp; edit</name>
    <name xml:lang="es">Abrir y editar</name>
    <command>editor %f</command>
    <description>Edit file</description>
    <description xml:lang="es">Editar archivo</description>
    <submenu>Herramientas</submenu>
    <unique-id>1234</unique-id>
    <range>1-1</range>
    <text-files/>
    <directories/>
  </action>
  <action>
    <icon>folder</icon>
    <name>All files</name>
    <command>echo %F</command>
    <image-files></image-files>
  </action>
  <action>
    <name>Sin comando</name>
  </action>
</actions>
"#;

    #[test]
    fn parses_uca_xml_actions_and_locale() {
        let actions = parse_uca_xml(SAMPLE);
        assert_eq!(actions.len(), 2);
        let first = &actions[0];
        assert_eq!(first.name, "Abrir y editar");
        assert_eq!(first.description, "Editar archivo");
        assert_eq!(first.command, "editor %f");
        assert_eq!(first.submenu, "Herramientas");
        assert_eq!(first.unique_id, "1234");
        assert_eq!(first.range, "1-1");
        assert_eq!(first.patterns, vec!["*.txt", "*.md"]);
        assert!(first.types.text && first.types.directories && !first.types.image);
        assert!(!first.allows_multiple());

        let second = &actions[1];
        assert_eq!(second.name, "All files");
        assert_eq!(second.patterns, vec!["*"]);
        assert!(second.types.image);
        assert!(second.allows_multiple());
        assert_eq!(second.description, "");
    }

    #[test]
    fn matches_types_patterns_multiple_and_range() {
        let root = std::env::temp_dir().join(format!("fm-uca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("carpeta")).unwrap();
        std::fs::write(root.join("nota.txt"), b"x").unwrap();
        std::fs::write(root.join("foto.png"), b"x").unwrap();
        let dir = UcaFile::from_path(&root.join("carpeta"));
        let txt = UcaFile::from_path(&root.join("nota.txt"));
        let png = UcaFile::from_path(&root.join("foto.png"));
        assert_eq!(dir.class, FileClass::Directory);
        assert_eq!(txt.class, FileClass::Text);
        assert_eq!(png.class, FileClass::Image);

        let mut action = UcaAction {
            name: "Test".into(),
            command: "echo %f".into(),
            patterns: vec!["*.txt".into()],
            types: UcaTypes {
                text: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(action.matches_files(std::slice::from_ref(&txt)));
        assert!(!action.matches_files(std::slice::from_ref(&png)));
        assert!(!action.matches_files(&[txt.clone(), txt.clone()]));
        action.command = "echo %F".into();
        assert!(action.matches_files(&[txt.clone(), txt.clone()]));
        action.patterns = vec!["*.png".into()];
        assert!(!action.matches_files(&[txt.clone()]));
        action.patterns = vec!["*.png".into()];
        action.types = UcaTypes {
            image: true,
            ..Default::default()
        };
        assert!(action.matches_files(std::slice::from_ref(&png)));
        action.range = "2-3".into();
        assert!(!action.matches_files(std::slice::from_ref(&png)));
        assert!(action.matches_files(&[png.clone(), png.clone()]));
        action.types = UcaTypes::default();
        assert!(!action.matches_files(std::slice::from_ref(&png)));
        assert!(!action.matches_files(&[]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn expands_tokens_with_shell_quoting_and_uris() {
        let files = vec![
            PathBuf::from("/home/spin/Mis Documentos/a'b.txt"),
            PathBuf::from("/tmp/otro.md"),
        ];
        assert_eq!(
            expand_command("echo %f", &files),
            "echo '/home/spin/Mis Documentos/a'\\''b.txt'"
        );
        assert_eq!(
            expand_command("echo %n %N", &files),
            "echo 'a'\\''b.txt' 'a'\\''b.txt' 'otro.md'"
        );
        assert_eq!(
            expand_command("echo %d %D", &files),
            "echo '/home/spin/Mis Documentos' '/home/spin/Mis Documentos' '/tmp'"
        );
        assert_eq!(
            expand_command("echo %u %U", &files),
            "echo 'file:///home/spin/Mis%20Documentos/a%27b.txt' 'file:///home/spin/Mis%20Documentos/a%27b.txt' 'file:///tmp/otro.md'"
        );
        assert_eq!(expand_command("100%% %z", &files), "100% %z");
        assert_eq!(expand_command("echo %f", &[]), "echo ");
        assert_eq!(
            path_to_uri(Path::new("/tmp/á b.txt")),
            "file:///tmp/%C3%A1%20b.txt"
        );
    }
}
