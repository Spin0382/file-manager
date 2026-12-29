use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    #[allow(dead_code)]
    pub icon: Option<String>,
    pub exec: String,
    pub terminal: bool,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
struct DesktopEntry {
    id: String,
    name: String,
    exec: String,
    icon: Option<String>,
    terminal: bool,
    mime_types: Vec<String>,
}

pub fn mime_for(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".into();
    }
    if let Ok(output) = Command::new("xdg-mime")
        .arg("query")
        .arg("filetype")
        .arg(path)
        .output()
        && output.status.success()
    {
        let mime = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if mime.contains('/') && !mime.contains(char::is_whitespace) {
            return mime;
        }
    }
    if let Ok(output) = Command::new("gio")
        .args(["info", "-a", "standard::content-type"])
        .arg(path)
        .output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if let Some((_, value)) = line.trim().split_once("standard::content-type:") {
                let mime = value.trim().to_string();
                if mime.contains('/') {
                    return mime;
                }
            }
        }
    }
    mime_by_extension(path)
}

pub fn mime_by_extension(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "txt" | "md" | "log" | "rst" | "conf" | "cfg" | "ini" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tiff" | "tif" => "image/tiff",
        "heic" => "image/heic",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/x-wav",
        "m4a" | "aac" => "audio/mp4",
        "opus" => "audio/opus",
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "gz" | "tgz" => "application/gzip",
        "xz" | "txz" => "application/x-xz",
        "bz2" | "tbz2" => "application/x-bzip2",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "odt" => "application/vnd.oasis.opendocument.text",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rs" | "py" | "c" | "h" | "cpp" | "hpp" | "java" | "kt" | "go" | "sh" | "bash" | "zsh"
        | "toml" | "yaml" | "yml" | "sql" | "lua" | "rb" | "php" | "ts" | "tsx" | "jsx" => {
            "text/plain"
        }
        "ttf" | "otf" => "font/ttf",
        "woff" | "woff2" => "font/woff",
        "appimage" | "deb" | "rpm" | "run" | "bin" | "exe" | "msi" => "application/x-executable",
        "desktop" => "application/x-desktop",
        "iso" | "img" => "application/x-cd-image",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

fn parse_gio_mime(output: &str) -> (Option<String>, Vec<String>, Vec<String>) {
    let mut default = None;
    let mut registered = Vec::new();
    let mut recommended = Vec::new();
    let mut section = 0u8;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Default application for") {
            if let Some((_, id)) = rest.split_once(':') {
                let id = id.trim();
                if !id.is_empty() {
                    default = Some(id.to_string());
                }
            }
        } else if trimmed.starts_with("Registered applications:") {
            section = 1;
        } else if trimmed.starts_with("Recommended applications:") {
            section = 2;
        } else if (line.starts_with('\t') || line.starts_with(' ')) && trimmed.ends_with(".desktop")
        {
            match section {
                1 => registered.push(trimmed.to_string()),
                2 => recommended.push(trimmed.to_string()),
                _ => {}
            }
        }
    }
    (default, registered, recommended)
}

fn in_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

fn parse_desktop_entry(id: &str, content: &str) -> Option<DesktopEntry> {
    let mut in_entry = false;
    let mut name: Option<String> = None;
    let mut name_es: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut icon: Option<String> = None;
    let mut terminal = false;
    let mut no_display = false;
    let mut hidden = false;
    let mut entry_type: Option<String> = None;
    let mut mime_types: Vec<String> = Vec::new();
    let mut try_exec: Option<String> = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Name" => name = Some(value.to_string()),
            "Name[es]" => name_es = Some(value.to_string()),
            "Exec" => exec = Some(value.to_string()),
            "Icon" => icon = Some(value.to_string()),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "Type" => entry_type = Some(value.to_string()),
            "TryExec" => try_exec = Some(value.to_string()),
            "MimeType" => {
                mime_types = value
                    .split(';')
                    .map(str::trim)
                    .filter(|mime| !mime.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            _ => {}
        }
    }
    if no_display || hidden || entry_type.as_deref() != Some("Application") {
        return None;
    }
    let exec = exec?;
    if exec.trim().is_empty() {
        return None;
    }
    if let Some(try_exec) = try_exec
        && !try_exec.is_empty()
        && !in_path(&try_exec)
    {
        return None;
    }
    let name = name_es.or(name)?;
    Some(DesktopEntry {
        id: id.to_string(),
        name,
        exec,
        icon,
        terminal,
        mime_types,
    })
}

fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::places::home_dir().join(".local/share"));
    dirs.push(data_home.join("applications"));
    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .map(|value| std::env::split_paths(&value).collect::<Vec<_>>())
        .unwrap_or_else(|| {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        });
    for dir in data_dirs {
        dirs.push(dir.join("applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs.push(crate::places::home_dir().join(".local/share/flatpak/exports/share/applications"));
    dirs
}

fn load_desktop_entries(dirs: &[PathBuf]) -> HashMap<String, DesktopEntry> {
    let mut map = HashMap::new();
    for dir in dirs {
        let Ok(reader) = std::fs::read_dir(dir) else {
            continue;
        };
        for item in reader.flatten() {
            let path = item.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if map.contains_key(id) {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(entry) = parse_desktop_entry(id, &content) {
                map.insert(id.to_string(), entry);
            }
        }
    }
    map
}

fn collect_apps(mime: &str, gio_output: &str, desktop_dirs: &[PathBuf]) -> Vec<AppEntry> {
    let (default_id, registered, recommended) = parse_gio_mime(gio_output);
    let entries = load_desktop_entries(desktop_dirs);
    let mut ordered: Vec<String> = Vec::new();
    let push_id = |id: &str, ordered: &mut Vec<String>| {
        if entries.contains_key(id) && !ordered.iter().any(|existing| existing == id) {
            ordered.push(id.to_string());
        }
    };
    if let Some(default_id) = &default_id {
        push_id(default_id, &mut ordered);
    }
    for id in recommended.iter().chain(registered.iter()) {
        push_id(id, &mut ordered);
    }
    let mut extra: Vec<&DesktopEntry> = entries
        .values()
        .filter(|entry| entry.mime_types.iter().any(|candidate| candidate == mime))
        .collect();
    extra.sort_by(|a, b| crate::fs::natural_cmp(&a.name, &b.name));
    for entry in extra {
        push_id(&entry.id, &mut ordered);
    }
    ordered
        .into_iter()
        .filter_map(|id| {
            entries.get(&id).map(|entry| AppEntry {
                id: entry.id.clone(),
                name: entry.name.clone(),
                icon: entry.icon.clone(),
                exec: entry.exec.clone(),
                terminal: entry.terminal,
                is_default: default_id.as_deref() == Some(entry.id.as_str()),
            })
        })
        .collect()
}

pub fn apps_for(path: &Path) -> Vec<AppEntry> {
    let mime = mime_for(path);
    let gio_output = Command::new("gio")
        .args(["mime", &mime])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    let dirs = desktop_dirs();
    let mut apps = collect_apps(&mime, &gio_output, &dirs);
    if apps.is_empty()
        && let Ok(output) = Command::new("xdg-mime")
            .args(["query", "default", &mime])
            .output()
        && output.status.success()
    {
        let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !id.is_empty()
            && let Some(entry) = load_desktop_entries(&dirs).get(&id)
        {
            apps.push(AppEntry {
                id: entry.id.clone(),
                name: entry.name.clone(),
                icon: entry.icon.clone(),
                exec: entry.exec.clone(),
                terminal: entry.terminal,
                is_default: true,
            });
        }
    }
    apps
}

fn split_exec(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut chars = exec.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                if let Some(next) = chars.next() {
                    current.push(next);
                    has_token = true;
                }
            }
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    tokens
}

fn expand_exec(tokens: &[String], path: &Path) -> Vec<String> {
    let path_str = path.to_string_lossy().into_owned();
    let mut out = Vec::new();
    let mut used_path = false;
    for token in tokens {
        if matches!(token.as_str(), "%f" | "%F" | "%u" | "%U") {
            out.push(path_str.clone());
            used_path = true;
            continue;
        }
        if matches!(
            token.as_str(),
            "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m"
        ) {
            continue;
        }
        let mut expanded = token.clone();
        for code in ["%f", "%F", "%u", "%U"] {
            if expanded.contains(code) {
                expanded = expanded.replace(code, &path_str);
                used_path = true;
            }
        }
        for code in ["%i", "%c", "%k", "%d", "%D", "%n", "%N", "%v", "%m"] {
            if expanded.contains(code) {
                expanded = expanded.replace(code, "");
            }
        }
        if expanded.contains("%%") {
            expanded = expanded.replace("%%", "%");
        }
        if !expanded.is_empty() {
            out.push(expanded);
        }
    }
    if !used_path {
        out.push(path_str);
    }
    out
}

pub fn launch(app: &AppEntry, path: &Path) -> Result<(), String> {
    let tokens = split_exec(&app.exec);
    let args = expand_exec(&tokens, path);
    let Some((program, rest)) = args.split_first() else {
        return Err("La aplicación no tiene un comando válido".into());
    };
    let mut command = if app.terminal {
        let terminal = [
            "x-terminal-emulator",
            "xfce4-terminal",
            "gnome-terminal",
            "xterm",
        ]
        .into_iter()
        .find(|candidate| in_path(candidate))
        .ok_or_else(|| "No se encontró una terminal instalada".to_string())?;
        let mut cmd = Command::new(terminal);
        match terminal {
            "xfce4-terminal" => cmd.arg("-x"),
            "gnome-terminal" => cmd.arg("--"),
            _ => cmd.arg("-e"),
        };
        cmd.arg(program).args(rest);
        cmd
    } else {
        let mut cmd = Command::new(program);
        cmd.args(rest);
        cmd
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("No se pudo abrir con {}: {error}", app.name))
}

pub fn spawn_default(path: &Path) -> Result<std::process::Child, String> {
    let mut xdg = Command::new("xdg-open");
    xdg.arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    match xdg.spawn() {
        Ok(child) => Ok(child),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut gio = Command::new("gio");
            gio.arg("open")
                .arg(path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped());
            gio.spawn()
                .map_err(|gio_error| format!("No se pudo abrir: {gio_error}"))
        }
        Err(error) => Err(format!("No se pudo abrir: {error}")),
    }
}

pub fn check_default_status(
    output: std::io::Result<std::process::Output>,
    path: &Path,
) -> Result<(), String> {
    match output {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| path.display().to_string());
            if stderr.is_empty() {
                let code = output
                    .status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "?".to_string());
                Err(format!("No se pudo abrir «{name}» (código {code})"))
            } else {
                let first_line = stderr.lines().next().unwrap_or("").trim();
                Err(format!("No se pudo abrir «{name}»: {first_line}"))
            }
        }
        Err(error) => Err(format!("No se pudo abrir «{}»: {error}", path.display())),
    }
}

pub fn launch_default(path: &Path) -> Result<(), String> {
    let child = spawn_default(path)?;
    let output = child.wait_with_output();
    check_default_status(output, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-openwith-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_gio_mime_output() {
        let output = "Default application for “text/plain”: org.x.editor.desktop\nRegistered applications:\n\tlibreoffice-writer.desktop\n\torg.x.editor.desktop\nRecommended applications:\n\tlibreoffice-writer.desktop\n\torg.x.editor.desktop\n";
        let (default, registered, recommended) = parse_gio_mime(output);
        assert_eq!(default.as_deref(), Some("org.x.editor.desktop"));
        assert_eq!(
            registered,
            vec![
                "libreoffice-writer.desktop".to_string(),
                "org.x.editor.desktop".to_string()
            ]
        );
        assert_eq!(
            recommended,
            vec![
                "libreoffice-writer.desktop".to_string(),
                "org.x.editor.desktop".to_string()
            ]
        );
    }

    #[test]
    fn parses_desktop_entries_and_skips_hidden() {
        let content = r#"
[Desktop Entry]
Name=Text Editor
Name[es]=Editor de texto
Exec=xed %U
Icon=accessories-text-editor
Terminal=false
Type=Application
MimeType=text/plain;application/x-zerosize;
"#;
        let entry = parse_desktop_entry("org.x.editor.desktop", content).unwrap();
        assert_eq!(entry.name, "Editor de texto");
        assert_eq!(entry.exec, "xed %U");
        assert_eq!(entry.mime_types.len(), 2);
        assert!(!entry.terminal);

        let hidden = "[Desktop Entry]\nName=Oculta\nExec=foo\nType=Application\nNoDisplay=true\n";
        assert!(parse_desktop_entry("oculta.desktop", hidden).is_none());
        let link = "[Desktop Entry]\nName=Enlace\nExec=foo\nType=Link\n";
        assert!(parse_desktop_entry("enlace.desktop", link).is_none());
    }

    #[test]
    fn orders_apps_default_recommended_then_mime_matches() {
        let dir = temp_dir("apps");
        fs::write(
            dir.join("org.x.editor.desktop"),
            "[Desktop Entry]\nName=Editor\nExec=xed %U\nType=Application\nMimeType=text/plain;\n",
        )
        .unwrap();
        fs::write(
            dir.join("libreoffice-writer.desktop"),
            "[Desktop Entry]\nName=Writer\nExec=libreoffice --writer %U\nType=Application\nMimeType=text/plain;\n",
        )
        .unwrap();
        fs::write(
            dir.join("otro.desktop"),
            "[Desktop Entry]\nName=Otro\nExec=otro %f\nType=Application\nMimeType=text/plain;\n",
        )
        .unwrap();
        fs::write(
            dir.join("imagen.desktop"),
            "[Desktop Entry]\nName=Imagen\nExec=eog %f\nType=Application\nMimeType=image/png;\n",
        )
        .unwrap();
        let gio = "Default application for “text/plain”: org.x.editor.desktop\nRegistered applications:\n\tlibreoffice-writer.desktop\nRecommended applications:\n\tlibreoffice-writer.desktop\n";
        let apps = collect_apps("text/plain", gio, std::slice::from_ref(&dir));
        let ids: Vec<&str> = apps.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "org.x.editor.desktop",
                "libreoffice-writer.desktop",
                "otro.desktop"
            ]
        );
        assert!(apps[0].is_default);
        assert!(!apps[1].is_default);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn splits_and_expands_exec_lines() {
        assert_eq!(
            split_exec(r#"xed --new-window "%f""#),
            vec!["xed", "--new-window", "%f"]
        );
        assert_eq!(
            split_exec("sh -c 'echo hola'"),
            vec!["sh", "-c", "echo hola"]
        );
        assert_eq!(split_exec(r"app\ name %U"), vec!["app name", "%U"]);

        let path = Path::new("/tmp/foto.png");
        assert_eq!(
            expand_exec(&["xed".into(), "%U".into()], path),
            vec!["xed", "/tmp/foto.png"]
        );
        assert_eq!(
            expand_exec(&["app".into()], path),
            vec!["app", "/tmp/foto.png"]
        );
        assert_eq!(
            expand_exec(&["app".into(), "--file=%f".into(), "%i".into()], path),
            vec!["app", "--file=/tmp/foto.png"]
        );
    }

    #[test]
    fn default_launch_reports_failures() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        let path = Path::new("/tmp/raro.zzz");
        let ok = check_default_status(
            Ok(Output {
                status: ExitStatus::from_raw(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
            path,
        );
        assert!(ok.is_ok());
        let failed = check_default_status(
            Ok(Output {
                status: ExitStatus::from_raw(4 << 8),
                stdout: Vec::new(),
                stderr: b"sin aplicacion\n".to_vec(),
            }),
            path,
        )
        .unwrap_err();
        assert!(failed.contains("raro.zzz"));
        assert!(failed.contains("sin aplicacion"));
        let empty = check_default_status(
            Ok(Output {
                status: ExitStatus::from_raw(3 << 8),
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
            path,
        )
        .unwrap_err();
        assert!(empty.contains("código 3"));
    }

    #[test]
    fn mime_fallback_by_extension() {
        assert_eq!(mime_by_extension(Path::new("a.txt")), "text/plain");
        assert_eq!(mime_by_extension(Path::new("a.CSV")), "text/csv");
        assert_eq!(mime_by_extension(Path::new("a.png")), "image/png");
        assert_eq!(mime_by_extension(Path::new("a.zip")), "application/zip");
        assert_eq!(
            mime_by_extension(Path::new("a.unknown")),
            "application/octet-stream"
        );
    }
}
