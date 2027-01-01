use crate::fs::{Entry, ScriptKind, SpecialKind};
use std::io::Read;
use std::path::Path;

const SNIFF_LIMIT: usize = 256;

pub fn describe_entry(entry: &Entry) -> String {
    if entry.is_symlink {
        return describe_symlink(&entry.path, entry.target.as_deref(), !entry.is_broken_link);
    }
    if entry.is_dir() {
        return "carpeta".to_string();
    }
    if let Some(label) = describe_special(entry.special) {
        return label.to_string();
    }
    if let Some(script) = entry.script {
        return script_label(script).to_string();
    }
    if let Some(label) = label_for_name_or_extension(&entry.name, &entry.ext) {
        return label.to_string();
    }
    if entry.is_elf || entry.is_executable {
        return "ejecutable".to_string();
    }
    if let Some(bytes) = sniff_prefix(&entry.path)
        && let Some(label) = label_for_content(bytes.as_slice())
    {
        return label.to_string();
    }
    "archivo".to_string()
}

pub fn describe_entry_quick(entry: &Entry) -> String {
    if entry.is_symlink {
        return describe_symlink(&entry.path, entry.target.as_deref(), !entry.is_broken_link);
    }
    if entry.is_dir() {
        return "carpeta".to_string();
    }
    if let Some(label) = describe_special(entry.special) {
        return label.to_string();
    }
    if let Some(script) = entry.script {
        return script_label(script).to_string();
    }
    if let Some(label) = label_for_name_or_extension(&entry.name, &entry.ext) {
        return label.to_string();
    }
    if entry.is_elf || entry.is_executable {
        return "ejecutable".to_string();
    }
    "archivo".to_string()
}

fn describe_symlink(path: &Path, target: Option<&Path>, valid: bool) -> String {
    if !valid {
        return "enlace roto".to_string();
    }
    let target = target
        .map(Path::to_path_buf)
        .or_else(|| std::fs::read_link(path).ok());
    match target {
        Some(target) => format!("enlace a {}", target.display()),
        None => "enlace simbólico".to_string(),
    }
}

fn describe_special(special: SpecialKind) -> Option<&'static str> {
    match special {
        SpecialKind::None => None,
        SpecialKind::BlockDevice => Some("archivo de dispositivo de bloque"),
        SpecialKind::CharDevice => Some("archivo de dispositivo de caracteres"),
        SpecialKind::Socket => Some("socket"),
        SpecialKind::Fifo => Some("tubería"),
    }
}

fn script_label(script: ScriptKind) -> &'static str {
    match script {
        ScriptKind::Python => "script de Python",
        ScriptKind::Shell => "script de shell",
        ScriptKind::Node => "script de JavaScript",
        ScriptKind::Ruby => "script de Ruby",
        ScriptKind::Php => "script de PHP",
        ScriptKind::Perl => "script de Perl",
        ScriptKind::Lua => "script de Lua",
        ScriptKind::Other => "script",
    }
}

fn label_for_name_or_extension(name: &str, ext: &str) -> Option<&'static str> {
    let lower_name = name.to_ascii_lowercase();
    let ext = ext.to_ascii_lowercase();
    if lower_name.ends_with(".service") || lower_name.ends_with(".service.in") {
        return Some("archivo de servicio de D-Bus");
    }
    if lower_name.ends_with(".desktop") || lower_name.ends_with(".desktop.in") {
        return Some("archivo de escritorio");
    }
    if lower_name == "meson.build" || lower_name.ends_with(".meson.build") {
        return Some("archivo de compilación de Meson");
    }
    if lower_name == "cmakelists.txt" {
        return Some("archivo CMake");
    }
    if lower_name.starts_with(".git") {
        return Some("archivo de configuración de Git");
    }
    if lower_name.starts_with(".clang-format") || lower_name == ".editorconfig" {
        return Some("archivo de configuración");
    }
    if [
        "copying",
        "license",
        "licence",
        "authors",
        "thanks",
        "news",
        "hacking",
        "faq",
        "changelog",
    ]
    .iter()
    .any(|prefix| lower_name.starts_with(prefix))
    {
        return Some("documento de texto sin formato");
    }
    if lower_name.ends_with(".policy") || lower_name.ends_with(".policy.in") {
        return Some("archivo de políticas");
    }
    label_for_extension(&ext)
}

fn label_for_extension(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "py" | "pyw" | "pyc" | "pyo" => "script de Python",
        "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" => "script de shell",
        "pl" | "pm" => "script de Perl",
        "rb" => "script de Ruby",
        "php" => "script de PHP",
        "lua" => "script de Lua",
        "js" | "mjs" | "cjs" => "script de JavaScript",
        "ts" | "tsx" => "código fuente TypeScript",
        "jsx" => "código fuente JavaScript",
        "c" => "código fuente C",
        "h" => "archivo de cabecera C",
        "cc" | "cpp" | "cxx" | "c++" => "código fuente C++",
        "hh" | "hpp" | "hxx" | "h++" => "archivo de cabecera C++",
        "rs" => "código fuente Rust",
        "go" => "código fuente Go",
        "java" => "código fuente Java",
        "kt" | "kts" => "código fuente Kotlin",
        "swift" => "código fuente Swift",
        "dart" => "código fuente Dart",
        "scala" => "código fuente Scala",
        "cs" => "código fuente C#",
        "html" | "htm" => "documento HTML",
        "css" => "hoja de estilo CSS",
        "scss" | "sass" | "less" => "hoja de estilo",
        "json" => "archivo JSON",
        "xml" => "documento XML",
        "yaml" | "yml" => "archivo YAML",
        "toml" => "archivo TOML",
        "ini" | "conf" | "cfg" => "archivo de configuración",
        "sql" => "archivo SQL",
        "tex" => "documento LaTeX",
        "md" | "markdown" => "documento Markdown",
        "rst" => "documento reStructuredText",
        "txt" | "log" => "documento de texto sin formato",
        "csv" => "hoja de cálculo CSV",
        "rtf" => "documento de texto enriquecido",
        "pdf" => "documento PDF",
        "doc" | "docx" => "documento de Word",
        "odt" => "documento de texto OpenDocument",
        "xls" | "xlsx" => "hoja de cálculo de Excel",
        "ods" => "hoja de cálculo OpenDocument",
        "ppt" | "pptx" => "presentación de PowerPoint",
        "odp" => "presentación OpenDocument",
        "png" => "imagen PNG",
        "jpg" | "jpeg" => "imagen JPEG",
        "gif" => "imagen GIF",
        "webp" => "imagen WebP",
        "svg" => "imagen SVG",
        "bmp" => "imagen BMP",
        "ico" => "icono",
        "tiff" | "tif" => "imagen TIFF",
        "heic" | "heif" => "imagen HEIF",
        "psd" => "imagen de Photoshop",
        "raw" => "imagen RAW",
        "mp3" => "archivo de audio MP3",
        "flac" => "archivo de audio FLAC",
        "ogg" | "oga" => "archivo de audio Ogg Vorbis",
        "wav" => "archivo de audio WAV",
        "m4a" | "aac" => "archivo de audio AAC",
        "opus" => "archivo de audio Opus",
        "mid" | "midi" => "archivo MIDI",
        "mp4" | "m4v" => "vídeo MP4",
        "mkv" => "vídeo Matroska",
        "avi" => "vídeo AVI",
        "mov" => "vídeo QuickTime",
        "webm" => "vídeo WebM",
        "wmv" => "vídeo Windows Media",
        "flv" => "vídeo Flash",
        "mpg" | "mpeg" => "vídeo MPEG",
        "ogv" => "vídeo Ogg",
        "3gp" => "vídeo 3GPP",
        "srt" | "vtt" | "ass" | "ssa" | "sub" => "subtítulos",
        "zip" => "carpeta comprimida (en zip)",
        "7z" => "archivo 7z",
        "rar" => "archivo RAR",
        "tar" => "archivo TAR",
        "gz" | "tgz" => "archivo comprimido Gzip",
        "xz" | "txz" => "archivo comprimido XZ",
        "bz2" | "tbz2" => "archivo comprimido Bzip2",
        "zst" => "archivo comprimido Zstandard",
        "iso" | "img" => "imagen de disco",
        "deb" => "paquete Debian",
        "rpm" => "paquete RPM",
        "apk" => "paquete Android",
        "jar" => "archivo JAR de Java",
        "class" => "clase Java",
        "ttf" => "fuente TrueType",
        "otf" => "fuente OpenType",
        "woff" | "woff2" => "fuente web",
        "appimage" => "paquete de aplicación AppImage",
        "run" | "bin" | "out" | "exe" | "msi" => "ejecutable",
        "desktop" => "archivo de escritorio",
        "service" => "archivo de servicio de D-Bus",
        "so" => "biblioteca compartida",
        "o" | "obj" => "archivo de objeto",
        "a" => "biblioteca estática",
        "diff" | "patch" => "parche",
        "torrent" => "archivo torrent",
        "lnk" | "url" => "acceso directo",
        "bak" | "tmp" => "archivo temporal",
        "in" => "plantilla",
        _ => return None,
    })
}

fn sniff_prefix(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; SNIFF_LIMIT];
    let read = file.read(&mut buffer).ok()?;
    buffer.truncate(read);
    Some(buffer)
}

fn label_for_content(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x7fELF") {
        return Some("ejecutable");
    }
    if bytes.starts_with(b"MZ") {
        return Some("ejecutable");
    }
    if bytes.starts_with(b"#!") {
        return Some(script_label_from_shebang(bytes));
    }
    None
}

fn script_label_from_shebang(bytes: &[u8]) -> &'static str {
    let line_end = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(bytes.len());
    let line = String::from_utf8_lossy(&bytes[..line_end]).to_ascii_lowercase();
    if line.contains("python") {
        "script de Python"
    } else if line.contains("node") {
        "script de JavaScript"
    } else if line.contains("perl") {
        "script de Perl"
    } else if line.contains("ruby") {
        "script de Ruby"
    } else if line.contains("php") {
        "script de PHP"
    } else if line.contains("lua") {
        "script de Lua"
    } else if line.contains("fish")
        || line.contains("/sh")
        || line.contains("bash")
        || line.contains("zsh")
        || line.contains("dash")
        || line.contains("ksh")
    {
        "script de shell"
    } else {
        "script"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs;
    use std::fs as stdfs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-kind-{tag}-{}", std::process::id()));
        let _ = stdfs::remove_dir_all(&dir);
        stdfs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry_for(path: &Path) -> Entry {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        fs::entry_for(path.to_path_buf(), name, String::new())
    }

    #[test]
    fn labels_describe_scripts_executables_and_configs() {
        let root = temp_dir("labels");
        let python = root.join("script.py");
        stdfs::write(&python, b"print('hola')\n").unwrap();
        assert_eq!(describe_entry(&entry_for(&python)), "script de Python");
        assert_eq!(
            describe_entry_quick(&entry_for(&python)),
            "script de Python"
        );

        let shell = root.join("run.sh");
        stdfs::write(&shell, b"#!/bin/sh\necho ok\n").unwrap();
        assert_eq!(describe_entry(&entry_for(&shell)), "script de shell");

        let elf = root.join("binario");
        stdfs::write(&elf, b"\x7fELF\x02\x01\x01\x00").unwrap();
        stdfs::set_permissions(&elf, stdfs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(describe_entry(&entry_for(&elf)), "ejecutable");
        assert_eq!(describe_entry_quick(&entry_for(&elf)), "ejecutable");

        let unknown_exec = root.join("lanzador");
        stdfs::write(&unknown_exec, b"texto plano").unwrap();
        stdfs::set_permissions(&unknown_exec, stdfs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(describe_entry(&entry_for(&unknown_exec)), "ejecutable");

        let plain = root.join("notas");
        stdfs::write(&plain, b"texto plano").unwrap();
        assert_eq!(describe_entry(&entry_for(&plain)), "archivo");

        let service = root.join("org.xfce.Thunar.FileManager1.service.in");
        stdfs::write(&service, b"[D-BUS Service]\n").unwrap();
        assert_eq!(
            describe_entry(&entry_for(&service)),
            "archivo de servicio de D-Bus"
        );

        let desktop = root.join("app.desktop");
        stdfs::write(&desktop, b"[Desktop Entry]\n").unwrap();
        assert_eq!(
            describe_entry(&entry_for(&desktop)),
            "archivo de escritorio"
        );

        let header = root.join("xfce-revision.h");
        stdfs::write(&header, b"#define X 1\n").unwrap();
        assert_eq!(describe_entry(&entry_for(&header)), "archivo de cabecera C");

        let meson = root.join("meson.build");
        stdfs::write(&meson, b"project('x')\n").unwrap();
        assert_eq!(
            describe_entry(&entry_for(&meson)),
            "archivo de compilación de Meson"
        );

        let shebang_unknown = root.join("tarea");
        stdfs::write(&shebang_unknown, b"#!/usr/bin/env perl\nprint 1;\n").unwrap();
        assert_eq!(
            describe_entry(&entry_for(&shebang_unknown)),
            "script de Perl"
        );

        let folder = root.join("carpeta");
        stdfs::create_dir_all(&folder).unwrap();
        assert_eq!(describe_entry(&entry_for(&folder)), "carpeta");
        assert_eq!(describe_entry_quick(&entry_for(&folder)), "carpeta");
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn symlink_labels_report_target_or_broken_state() {
        let root = temp_dir("symlink");
        let target = root.join("destino.txt");
        stdfs::write(&target, b"hola").unwrap();
        let link = root.join("enlace");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            describe_entry(&entry_for(&link)),
            format!("enlace a {}", target.display())
        );
        assert_eq!(
            describe_entry_quick(&entry_for(&link)),
            format!("enlace a {}", target.display())
        );
        let broken = root.join("roto");
        std::os::unix::fs::symlink(root.join("no-existe"), &broken).unwrap();
        assert_eq!(describe_entry(&entry_for(&broken)), "enlace roto");
        assert_eq!(describe_entry_quick(&entry_for(&broken)), "enlace roto");
        let _ = stdfs::remove_dir_all(&root);
    }
}
