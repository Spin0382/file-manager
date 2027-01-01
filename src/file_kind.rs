use crate::fs::{Entry, EntryKind, ScriptKind, SpecialKind};
use std::collections::{HashMap, VecDeque};
use std::fs::Metadata;
use std::io::Read;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const SNIFF_LIMIT: usize = 4096;
const SNIFF_CACHE_LIMIT: usize = 1024;

const DBUS_HEADERS: &[&str] = &["[D-BUS Service]"];
const SYSTEMD_HEADERS: &[&str] = &[
    "[Unit]",
    "[Install]",
    "[Automount]",
    "[Mount]",
    "[Path]",
    "[Scope]",
    "[Service]",
    "[Slice]",
    "[Socket]",
    "[Swap]",
    "[Timer]",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Quick,
    Full,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShebangKind {
    Python,
    Python3,
    Shell,
    Csh,
    Fish,
    Perl,
    Ruby,
    Php,
    Lua,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    size: u64,
}

struct SniffCache {
    entries: HashMap<CacheKey, &'static str>,
    order: VecDeque<CacheKey>,
}

#[allow(dead_code)]
pub fn describe_entry(entry: &Entry) -> String {
    describe_entry_status(entry)
}

#[allow(dead_code)]
pub fn describe_entry_quick(entry: &Entry) -> String {
    describe_entry_details_quick(entry)
}

pub fn describe_entry_status(entry: &Entry) -> String {
    if entry.is_symlink {
        if entry.is_broken_link {
            return "enlace roto".to_string();
        }
        return match symlink_target_text(entry) {
            Some(target) => format!("enlace a {target}"),
            None => "enlace simbólico".to_string(),
        };
    }
    describe_non_symlink(entry, Mode::Full).to_string()
}

#[allow(dead_code)]
pub fn describe_entry_properties(entry: &Entry) -> String {
    if entry.is_symlink {
        if entry.is_broken_link {
            return "enlace roto".to_string();
        }
        let description = symlink_target_description(entry, Mode::Full);
        return format!("{description} (enlace)");
    }
    let description = describe_non_symlink(entry, Mode::Full);
    if is_mount_point(&entry.path) {
        format!("{description} (punto de montaje)")
    } else {
        description.to_string()
    }
}

#[allow(dead_code)]
pub fn describe_entry_details(entry: &Entry) -> String {
    describe_details(entry, Mode::Full)
}

pub fn describe_entry_details_quick(entry: &Entry) -> String {
    describe_details(entry, Mode::Quick)
}

fn describe_details(entry: &Entry, mode: Mode) -> String {
    if entry.is_symlink {
        if entry.is_broken_link {
            return "enlace roto".to_string();
        }
        let description = symlink_target_description(entry, mode);
        return match symlink_target_text(entry) {
            Some(target) => format!("{description} (enlace a {target})"),
            None => "enlace simbólico".to_string(),
        };
    }
    describe_non_symlink(entry, mode).to_string()
}

fn describe_non_symlink(entry: &Entry, mode: Mode) -> &'static str {
    if entry.is_dir() {
        return "carpeta";
    }
    if let Some(label) = special_label(entry.special) {
        return label;
    }
    if entry.kind == EntryKind::File && entry.size == 0 {
        return "documento vacío";
    }
    if let Some(label) = label_for_exact_name(&entry.name) {
        return label;
    }
    if let Some(label) = label_for_compound_extension(&entry.name) {
        return label;
    }
    let ext = entry.ext.to_ascii_lowercase();
    if let Some(label) = label_for_extension_quick(&entry.name, &ext) {
        if is_ambiguous_extension(&ext) {
            if let Some(cached) = cache_lookup_entry(entry) {
                return cached;
            }
            if mode == Mode::Full {
                let full =
                    label_for_extension_full(&entry.name, &ext, &entry.path).unwrap_or(label);
                cache_store_entry(entry, full);
                return full;
            }
        }
        return label;
    }
    if let Some(label) = label_for_name_wildcards(&entry.name) {
        return label;
    }
    if mode == Mode::Full && entry.is_elf {
        return "ejecutable";
    }
    if let Some(cached) = cache_lookup_entry(entry) {
        return cached;
    }
    if mode == Mode::Full
        && let Some(label) = sniff_content(&entry.path)
    {
        cache_store_entry(entry, label);
        return label;
    }
    if strip_in_suffixes(&entry.name).is_some() {
        return quick_in_label(&entry.name);
    }
    quick_no_glob_fallback(&ext, entry.script, entry.is_elf)
}

fn symlink_target_text(entry: &Entry) -> Option<String> {
    entry
        .target
        .as_ref()
        .map(|target| target.display().to_string())
        .or_else(|| {
            std::fs::read_link(&entry.path)
                .ok()
                .map(|target| target.display().to_string())
        })
}

fn resolve_link_target_path(entry: &Entry) -> Option<PathBuf> {
    let mut target = entry
        .target
        .clone()
        .or_else(|| std::fs::read_link(&entry.path).ok())?;
    if !target.is_absolute()
        && let Some(parent) = entry.path.parent()
    {
        target = parent.join(target);
    }
    Some(target)
}

fn symlink_target_name(entry: &Entry) -> String {
    let resolved = resolve_link_target_path(entry);
    let resolved_name = resolved.as_deref().and_then(Path::file_name);
    let target_name = entry.target.as_deref().and_then(Path::file_name);
    resolved_name
        .or(target_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn symlink_target_description(entry: &Entry, mode: Mode) -> &'static str {
    if entry.link_target_is_dir {
        return "carpeta";
    }
    let name = symlink_target_name(entry);
    if mode == Mode::Quick {
        return describe_path_quick(&name, false);
    }
    match resolve_link_target_path(entry) {
        Some(path) => describe_path_full(&path, &name),
        None => describe_path_quick(&name, false),
    }
}

fn describe_path_full(path: &Path, name: &str) -> &'static str {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.is_dir() {
            return "carpeta";
        }
        if !meta.is_file() {
            let file_type = meta.file_type();
            if file_type.is_block_device() {
                return "dispositivo de bloques";
            }
            if file_type.is_char_device() {
                return "dispositivo de caracteres";
            }
            if file_type.is_socket() {
                return "zócalo";
            }
            if file_type.is_fifo() {
                return "canalización";
            }
        }
        if meta.is_file() && meta.len() == 0 {
            return "documento vacío";
        }
    }
    if let Some(label) = label_for_exact_name(name) {
        return label;
    }
    if let Some(label) = label_for_compound_extension(name) {
        return label;
    }
    let ext = extension_of(name).to_ascii_lowercase();
    if let Some(label) = label_for_extension_full(name, &ext, path) {
        return label;
    }
    if let Some(label) = label_for_name_wildcards(name) {
        return label;
    }
    if let Some(label) = sniff_content(path) {
        return label;
    }
    if strip_in_suffixes(name).is_some() {
        return quick_in_label(name);
    }
    quick_no_glob_fallback(&ext, None, false)
}

fn describe_path_quick(name: &str, is_dir_hint: bool) -> &'static str {
    if is_dir_hint {
        return "carpeta";
    }
    if let Some(label) = label_for_exact_name(name) {
        return label;
    }
    if let Some(label) = label_for_compound_extension(name) {
        return label;
    }
    let ext = extension_of(name).to_ascii_lowercase();
    if let Some(label) = label_for_extension_quick(name, &ext) {
        return label;
    }
    if let Some(label) = label_for_name_wildcards(name) {
        return label;
    }
    if strip_in_suffixes(name).is_some() {
        return quick_in_label(name);
    }
    quick_no_glob_fallback(&ext, None, false)
}

#[allow(dead_code)]
fn is_mount_point(path: &Path) -> bool {
    if path == Path::new("/") {
        return true;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_dir() {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let Ok(parent_meta) = std::fs::metadata(parent) else {
        return false;
    };
    meta.dev() != parent_meta.dev()
}

fn special_label(special: SpecialKind) -> Option<&'static str> {
    match special {
        SpecialKind::None => None,
        SpecialKind::BlockDevice => Some("dispositivo de bloques"),
        SpecialKind::CharDevice => Some("dispositivo de caracteres"),
        SpecialKind::Socket => Some("zócalo"),
        SpecialKind::Fifo => Some("canalización"),
    }
}

fn label_for_exact_name(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    let label = match lower.as_str() {
        "cmakelists.txt" => "código fuente en CMake",
        "meson.build" | "meson_options.txt" => "código fuente en Meson",
        "makefile" | "gnumakefile" => "archivo de generación Makefile",
        "authors" => "lista de autores",
        "copying" => "términos de licencia",
        "changelog" => "documento de registro de cambios",
        "install" => "instrucciones de instalación",
        "todo.txt" => "archivo Todo.txt",
        "credits" => "créditos de autoría",
        "cacerts" => "almacén de claves de Java",
        "pom.xml" | "settings.xml" => "archivo de descripción de Maven",
        "core" => "datos de cierre inesperado de programa",
        "gmon.out" => "resultados de generador de perfiles",
        "sconstruct" | "sconscript" => "archivo de configuración de SCons",
        "project.godot" => "proyecto de motor Godot",
        _ => return None,
    };
    Some(label)
}

fn label_for_compound_extension(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") {
        return Some("archivador TAR (comprimido con GZIP)");
    }
    if lower.ends_with(".tar.xz") {
        return Some("archivador TAR (comprimido con XZ)");
    }
    if lower.ends_with(".tar.bz2") {
        return Some("archivador TAR (comprimido con BZIP2)");
    }
    if lower.ends_with(".tar.bz") {
        return Some("archivador TAR (comprimido con BZIP1)");
    }
    if lower.ends_with(".tar.zst") {
        return Some("archivador TAR (comprimido con Zstandard)");
    }
    if lower.ends_with(".tar.lz4") {
        return Some("archivador TAR (comprimido con LZ4)");
    }
    if lower.ends_with(".tar.lzma") {
        return Some("archivador TAR (comprimido con LZMA)");
    }
    if lower.ends_with(".tar.lz") {
        return Some("archivador TAR (comprimido con LZIP)");
    }
    if let Some(index) = lower.rfind(".so.")
        && lower[index + 4..].starts_with(|character: char| character.is_ascii_digit())
    {
        return Some("biblioteca compartida");
    }
    None
}

fn label_for_name_wildcards(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with('~') || lower.ends_with('%') {
        return Some("archivo de copia de respaldo");
    }
    if lower.starts_with("readme") {
        return Some("documento README");
    }
    if lower.starts_with("makefile.") {
        return Some("archivo de generación Makefile");
    }
    for prefix in [
        "authors",
        "copying",
        "changelog",
        "install",
        "news",
        "thanks",
        "hacking",
        "faq",
    ] {
        if lower
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('.'))
        {
            return Some("documento de texto sin formato");
        }
    }
    None
}

fn is_ambiguous_extension(ext: &str) -> bool {
    matches!(
        ext,
        "py" | "service" | "ui" | "pot" | "exe" | "dll" | "scr" | "cpl" | "drv"
    )
}

fn label_for_extension_full(name: &str, ext: &str, path: &Path) -> Option<&'static str> {
    match ext {
        "py" => Some(python_label_for_path(path)),
        "service" => Some(service_label_for_path(path)),
        "ui" => Some(ui_label_for_path(path)),
        "pot" => Some(pot_label_for_path(path)),
        "exe" | "dll" | "scr" | "cpl" | "drv" => Some(pe_label_for_path(path, ext)),
        _ => label_for_extension_quick(name, ext),
    }
}

fn label_for_extension_quick(name: &str, ext: &str) -> Option<&'static str> {
    if name.ends_with(".C") {
        return Some("código fuente en C++");
    }
    let label = match ext {
        "txt" | "asc" => "documento de texto sin formato",
        "log" => "registro de aplicaciones",
        "md" | "mkd" | "markdown" => "documento Markdown",
        "rst" => "documento ReStructuredText",
        "org" => "archivo modo Org",
        "csv" => "documento CSV",
        "tsv" => "documento TSV",
        "rtf" => "documento RTF",
        "pdf" => "documento PDF",
        "html" | "htm" => "documento HTML",
        "xhtml" | "xht" => "página XHTML",
        "css" => "hoja de estilos CSS",
        "scss" => "archivo de preprocesador SCSS",
        "sass" => "archivo de preprocesador de CSS Sass",
        "xml" | "xbl" | "xsd" | "rng" => "documento XML",
        "xsl" | "xslt" => "hoja de estilos XSLT",
        "dtd" => "archivo DTD",
        "its" => "archivo de traducción ITS",
        "json" => "documento JSON",
        "json5" => "documento JSON5",
        "jsonld" => "documento JSON-LD",
        "yaml" | "yml" => "documento YAML",
        "toml" => "documento TOML",
        "tex" | "ltx" | "sty" | "cls" | "dtx" | "ins" | "latex" => "documento de TeX",
        "bib" => "documento BibTeX",
        "po" => "archivo de traducción",
        "pot" => "plantilla de traducciones",
        "mo" => "mensajes traducidos (legibles por máquinas)",
        "ui" => "documento de interfaz de GTK Builder",
        "glade" => "proyecto de Glade",
        "doc" | "docx" => "Documento de Microsoft Word",
        "odt" => "Texto OpenDocument",
        "xls" | "xlsx" => "Hoja de cálculo de Microsoft Excel",
        "ods" => "Hoja de cálculo OpenDocument",
        "ppt" | "pptx" => "Presentación de Microsoft PowerPoint",
        "odp" => "Presentación OpenDocument",
        "odg" => "Dibujo OpenDocument",
        "odf" => "Fórmula OpenDocument",
        "odb" => "base de datos ODB",
        "odc" => "gráfico ODC",
        "epub" => "documento de libro electrónico",
        "mobi" => "libro electrónico de Mobipocket",
        "azw3" => "documento de libro de Kindle",
        "fb2" => "documento FictionBook",
        "djvu" => "imagen DjVu",
        "ps" => "documento PostScript",
        "eps" => "imagen EPS",
        "ai" => "documento de Adobe Illustrator",
        "cdr" => "dibujo de Corel Draw",
        "ics" => "calendario VCS/ICS",
        "vcf" | "vcard" => "tarjeta de visita electrónica",
        "eml" => "mensaje de correo electrónico",
        "mbox" => "archivo de buzón de correo",
        "mht" | "mhtml" => "archivador web MHTML",
        "torrent" => "archivo semilla de BitTorrent",
        "mdb" => "base de datos JET",
        "dbf" => "documento Xbase",
        "toc" => "índice de contenido de CD",
        "rc" => "Declaración de interfaz de usuario de KXMLGUI",
        "c" => "código fuente en C",
        "h" => "cabecera de código fuente en C",
        "cc" | "cpp" | "cxx" | "c++" => "código fuente en C++",
        "hh" | "hpp" | "hxx" | "h++" | "hp" => "cabecera de código fuente en C++",
        "py" | "pyx" | "wsgi" => "secuencia de órdenes en Python",
        "py3" | "py3x" | "pyi" => "secuencia de órdenes en Python 3",
        "sh" => "secuencia de órdenes de consola",
        "fish" => "secuencia de órdenes de consola Fish",
        "csh" => "secuencia de órdenes de consola en C",
        "ps1" => "secuencia de órdenes de PowerShell",
        "bat" => "archivo por lotes de DOS/Windows",
        "vbs" => "programa en VBScript",
        "vbe" => "Programa en VBScript codificado",
        "jse" => "programa en JScript codificado",
        "pl" | "pm" | "perl" | "pod" | "al" | "t" => "secuencia de órdenes en Perl",
        "rb" => "secuencia de órdenes en Ruby",
        "php" | "php3" | "php4" | "php5" | "phps" => "secuencia de órdenes en PHP",
        "lua" => "secuencia de órdenes en Lua",
        "rs" => "código fuente en Rust",
        "go" => "código fuente en Go",
        "java" => "código fuente en Java",
        "kt" => "código fuente en Kotlin",
        "scala" | "sc" => "código fuente en Scala",
        "cs" => "código fuente en C#",
        "dart" => "código fuente Dart",
        "js" | "mjs" | "jsm" => "programa en JavaScript",
        "ts" => "catálogo de mensajes",
        "tsx" => "Tiled tileset files",
        "m" => "código fuente en Objective-C",
        "mm" => "código fuente en Objective-C++",
        "groovy" | "gvy" | "gy" | "gsh" => "código fuente en Groovy",
        "gradle" => "secuencia de órdenes de Gradle",
        "pas" => "código fuente en Pascal",
        "f" | "f90" | "f95" | "for" => "código fuente en Fortran",
        "hs" => "código fuente en Haskell",
        "lhs" => "código fuente en LHS",
        "ml" | "mli" => "código fuente en OCaml",
        "lisp" => "código fuente en Common Lisp",
        "el" => "código fuente en Lisp de Emacs",
        "scm" | "ss" => "código fuente en Scheme",
        "erl" => "código fuente en Erlang",
        "ex" | "exs" => "código fuente Elixir",
        "nim" => "código fuente en Nim",
        "v" => "código fuente en Verilog",
        "vhd" => "código fuente en VHDL",
        "d" => "código fuente en D",
        "cr" => "código fuente en Crystal",
        "jl" => "código fuente en Julia",
        "awk" => "secuencia de órdenes en AWK",
        "tcl" => "secuencia de órdenes en Tcl",
        "sql" => "código SQL",
        "diff" | "patch" => "diferencias entre archivos",
        "cmake" => "código fuente en CMake",
        "mk" | "mak" => "archivo de generación Makefile",
        "m4" => "macro M4",
        "png" => "imagen PNG",
        "jpg" | "jpeg" | "jpe" => "imagen JPEG",
        "gif" => "imagen GIF",
        "webp" => "imagen WebP",
        "svg" => "imagen SVG",
        "svgz" => "imagen SVG comprimida",
        "bmp" | "dib" => "imagen BMP de Windows",
        "ico" => "icono de Windows",
        "icns" => "icono de OS X",
        "tif" | "tiff" => "imagen TIFF",
        "heic" | "heif" => "imagen HEIF",
        "avif" => "imagen AVIF",
        "jxl" => "imagen JPEG XL",
        "psd" => "imagen de Photoshop",
        "xcf" => "imagen del GIMP",
        "ppm" => "imagen PPM",
        "pnm" => "imagen PNM",
        "pgm" => "imagen PGM",
        "pbm" => "imagen PBM",
        "xpm" => "imagen XPM",
        "pcx" => "imagen PCX",
        "tga" => "imagen TGA",
        "cr2" => "imagen en bruto CR2 de Canon",
        "nef" => "imagen en bruto NEF de Nikon",
        "raw" | "rw2" => "imagen en bruto de Panasonic",
        "dng" => "negativo DNG de Adobe",
        "arw" => "imagen en bruto ARW de Sony",
        "sr2" => "imagen en bruto SR2 de Sony",
        "orf" => "imagen en bruto ORF de Olympus",
        "mp3" => "sonido MP3",
        "flac" => "sonido FLAC",
        "ogg" | "oga" | "opus" => "sonido Ogg",
        "wav" => "sonido WAV",
        "m4a" => "sonido MPEG-4",
        "m4b" => "audiolibro MPEG-4",
        "aac" => "sonido AAC",
        "mid" | "midi" => "sonido MIDI",
        "wma" => "sonido de Windows Media",
        "aif" | "aiff" => "sonido AIFF/Amiga/Mac",
        "aifc" => "sonido AIFC",
        "ape" => "sonido de Monkey",
        "wv" => "sonido WavPack",
        "mpc" => "sonido Musepack",
        "dsf" => "sonido DSF",
        "dff" => "sonido DSDIFF",
        "ac3" => "sonido Dolby Digital",
        "mka" => "sonido Matroska",
        "mod" => "sonido de Amiga SoundTracker",
        "mp4" | "m4v" | "f4v" => "vídeo MPEG-4",
        "mkv" => "vídeo Matroska",
        "avi" | "divx" => "vídeo AVI",
        "mov" => "vídeo QuickTime",
        "webm" => "vídeo WebM",
        "wmv" => "vídeo de Windows Media",
        "flv" => "vídeo Flash",
        "mpg" | "mpeg" | "mpe" | "vob" => "vídeo MPEG",
        "ogv" => "vídeo Ogg",
        "3gp" => "archivo multimedia 3GPP",
        "3g2" => "archivo multimedia 3GPP2",
        "m2ts" | "mts" => "flujo de transporte MPEG-2",
        "ogm" => "vídeo OGM",
        "rm" | "rmvb" => "documento RealMedia",
        "asf" => "vídeo ASF",
        "smi" => "documento SMIL",
        "srt" => "subtítulos SubRip",
        "vtt" => "subtítulos WebVTT",
        "ass" | "ssa" => "subtítulos SSA",
        "sub" => "subtítulos de MicroDVD",
        "sami" => "subtítulos SAMI",
        "ttf" => "tipo de letra TrueType",
        "otf" => "tipo de letra OpenType",
        "woff" => "tipo de letra WOFF",
        "woff2" => "tipo de letra WOFF2",
        "ttc" => "colección tipográfica",
        "pfa" | "pfb" => "tipo de letra PostScript Type-1",
        "afm" => "métricas tipográficas de Adobe",
        "zip" => "archivador Zip",
        "7z" => "archivador 7-zip",
        "rar" => "archivador RAR",
        "tar" => "archivador Tar",
        "gz" => "archivador GZIP",
        "tgz" => "archivador TAR (comprimido con GZIP)",
        "xz" => "archivador XZ",
        "txz" => "archivador TAR (comprimido con XZ)",
        "bz2" => "archivador BZIP2",
        "tbz2" | "tb2" => "archivador TAR (comprimido con BZIP2)",
        "tbz" => "archivador TAR (comprimido con BZIP1)",
        "zst" => "archivador Zstandard",
        "tzst" => "archivador TAR (comprimido con Zstandard)",
        "lz4" => "archivador LZ4",
        "lzma" => "archivador LZMA",
        "tlz" => "archivador TAR (comprimido con LZMA)",
        "lz" => "archivador Lzip",
        "z" => "archivo comprimido de Unix",
        "iso" => "imagen de CD en bruto",
        "img" => "imagen de disco en bruto",
        "vmdk" => "imagen de disco VMDK",
        "vdi" => "imagen de disco VDI",
        "qcow" | "qcow2" => "imagen de disco QCOW de QEMU",
        "vhdx" => "imagen de disco VHDX",
        "dmg" => "imagen de disco de Apple",
        "deb" => "paquete de Debian",
        "rpm" => "paquete RPM",
        "apk" => "paquete de Android",
        "jar" => "archivador de Java",
        "war" => "archivo web",
        "class" => "clase de Java",
        "appimage" => "paquete de aplicación AppImage",
        "msi" => "paquete de instalación de Windows",
        "msix" => "paquete de la tienda de aplicaciones de Windows",
        "cab" => "archivador Cabinet de Microsoft",
        "exe" | "dll" | "com" | "scr" | "cpl" | "drv" => "Windows or DOS program",
        "lib" | "sys" | "efi" | "ocx" => "Windows or EFI program",
        "so" => "biblioteca compartida",
        "o" => "código de objeto",
        "a" => "archivador AR",
        "wasm" => "módulo binario de WASM",
        "desktop" | "kdelnk" => "entrada de escritorio",
        "service" => "archivo de servicio de D-Bus",
        "socket" | "timer" | "mount" | "automount" | "target" | "path" | "scope" | "slice"
        | "swap" | "device" => "archivo de unidad de Systemd",
        "lnk" => "Enlace de Windows",
        "url" => "acceso directo a Internet",
        "theme" => "tema",
        "bak" | "old" | "sik" => "archivo de copia de respaldo",
        "sqlite3" => "base de datos SQLite3",
        _ => return None,
    };
    Some(label)
}

fn quick_in_label(name: &str) -> &'static str {
    let Some(base) = strip_in_suffixes(name) else {
        return "documento de texto sin formato";
    };
    let lower = base.to_ascii_lowercase();
    let base_ext = extension_of(&lower);
    match base_ext {
        "xml" | "xsd" | "xbl" | "rng" | "policy" | "xsl" | "xslt" => "documento XML",
        "svg" => "imagen SVG",
        "html" | "htm" => "documento HTML",
        "h" | "c" | "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" => {
            "código fuente en C"
        }
        "py" | "pyx" | "wsgi" => "secuencia de órdenes en Python",
        "py3" => "secuencia de órdenes en Python 3",
        "sh" => "secuencia de órdenes de consola",
        "pl" | "pm" => "secuencia de órdenes en Perl",
        "rb" => "secuencia de órdenes en Ruby",
        "php" => "secuencia de órdenes en PHP",
        "lua" => "secuencia de órdenes en Lua",
        "js" => "programa en JavaScript",
        "po" => "archivo de traducción",
        "ui" => "documento de interfaz de GTK Builder",
        "service" => quick_service_in_label(&lower),
        _ => "documento de texto sin formato",
    }
}

fn quick_service_in_label(base_lower: &str) -> &'static str {
    let stem = base_lower.strip_suffix(".service").unwrap_or(base_lower);
    if stem.contains('.') {
        "archivo de servicio de D-Bus"
    } else {
        "archivo de unidad de Systemd"
    }
}

fn quick_no_glob_fallback(ext: &str, script: Option<ScriptKind>, is_elf: bool) -> &'static str {
    if is_elf {
        return "ejecutable";
    }
    if let Some(script) = script {
        return match script {
            ScriptKind::Python => "secuencia de órdenes en Python",
            ScriptKind::Shell => "secuencia de órdenes de consola",
            ScriptKind::Ruby => "secuencia de órdenes en Ruby",
            ScriptKind::Php => "secuencia de órdenes en PHP",
            ScriptKind::Perl => "secuencia de órdenes en Perl",
            ScriptKind::Lua => "secuencia de órdenes en Lua",
            ScriptKind::Node | ScriptKind::Other => "documento de texto sin formato",
        };
    }
    if ext.is_empty() {
        return "documento de texto sin formato";
    }
    match ext {
        "bash" | "zsh" | "ksh" | "dash" => "secuencia de órdenes de consola",
        "db" | "sqlite" => "base de datos SQLite3",
        "conf" | "cfg" | "ini" | "properties" | "env" | "tmp" | "temp" | "orig" | "swp" | "swo"
        | "lock" | "pid" | "out" | "err" | "less" | "styl" | "plist" | "strings" | "gresource"
        | "sum" | "ac" | "am" | "pc" | "jsonc" | "jsonl" | "ndjson" | "swift" | "kts" | "jsx"
        | "cjs" | "cmd" | "vue" | "svelte" | "astro" | "zig" | "r" | "luac" | "aux" | "msg"
        | "webloc" | "clj" | "cljs" | "cljc" | "edn" | "lsp" | "rkt" | "hrl" | "ex2" | "eex"
        | "leex" | "heex" | "pp" | "f03" | "m1v" | "m2v" | "sbv" | "azw" | "ipa" | "lzip"
        | "ear" | "aar" | "bpf" | "ko" | "dylib" | "psm1" | "wsf" | "db3" | "accdb" | "sed"
        | "list" | "symbols" | "ent" | "version" => "documento de texto sin formato",
        _ => "desconocido",
    }
}

fn strip_in_suffixes(name: &str) -> Option<&str> {
    let mut stem = name;
    let mut stripped = false;
    while let Some((prefix, suffix)) = stem.rsplit_once('.') {
        if !suffix.eq_ignore_ascii_case("in") || prefix.is_empty() {
            break;
        }
        stem = prefix;
        stripped = true;
    }
    (stripped && !stem.is_empty()).then_some(stem)
}

fn extension_of(name: &str) -> &str {
    match name.rfind('.') {
        Some(index) if index > 0 && index + 1 < name.len() => &name[index + 1..],
        _ => "",
    }
}

fn python_label_for_path(path: &Path) -> &'static str {
    let Some((bytes, _)) = read_prefix(path, 256) else {
        return "secuencia de órdenes en Python";
    };
    if matches!(parse_shebang(&bytes), Some(ShebangKind::Python3)) {
        "secuencia de órdenes en Python 3"
    } else {
        "secuencia de órdenes en Python"
    }
}

fn service_label_for_path(path: &Path) -> &'static str {
    let Some((bytes, _)) = read_prefix(path, 256) else {
        return "archivo de servicio de D-Bus";
    };
    if has_header_line(&bytes, SYSTEMD_HEADERS) {
        "archivo de unidad de Systemd"
    } else {
        "archivo de servicio de D-Bus"
    }
}

fn ui_label_for_path(path: &Path) -> &'static str {
    let Some((bytes, _)) = read_prefix(path, 256) else {
        return "documento de interfaz de Qt Designer";
    };
    if first_256_lower(&bytes).contains("<interface") {
        "documento de interfaz de GTK Builder"
    } else {
        "documento de interfaz de Qt Designer"
    }
}

fn pot_label_for_path(path: &Path) -> &'static str {
    let Some((bytes, _)) = read_prefix(path, 8) else {
        return "plantilla de traducciones";
    };
    if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        "Presentación de Microsoft PowerPoint"
    } else {
        "plantilla de traducciones"
    }
}

fn pe_label_for_path(path: &Path, ext: &str) -> &'static str {
    let Some((bytes, _)) = read_prefix(path, 256) else {
        return "Windows or DOS program";
    };
    pe_label(&bytes, ext)
}

fn pe_label(bytes: &[u8], ext: &str) -> &'static str {
    if has_pe_signature(bytes) {
        return "Windows or EFI program";
    }
    if has_ne_signature(bytes) {
        return "16-bit Windows program";
    }
    if is_dos_executable(bytes) && !matches!(ext, "dll" | "scr" | "cpl" | "drv") {
        return "DOS executable";
    }
    "Windows or DOS program"
}

fn read_prefix(path: &Path, limit: usize) -> Option<(Vec<u8>, Metadata)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() == 0 {
        return Some((Vec::new(), meta));
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; limit];
    let mut filled = 0;
    while filled < limit {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    buffer.truncate(filled);
    Some((buffer, meta))
}

fn sniff_content(path: &Path) -> Option<&'static str> {
    let (bytes, meta) = read_prefix(path, SNIFF_LIMIT)?;
    if meta.len() == 0 {
        return Some("documento vacío");
    }
    if bytes.is_empty() {
        return None;
    }
    Some(classify_content(&bytes))
}

fn first_256_lower(bytes: &[u8]) -> String {
    let window = &bytes[..bytes.len().min(256)];
    String::from_utf8_lossy(window).to_ascii_lowercase()
}

fn has_header_line(bytes: &[u8], headers: &[&str]) -> bool {
    let window = &bytes[..bytes.len().min(256)];
    window.split(|byte| *byte == b'\n').any(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        headers.iter().any(|header| line == header.as_bytes())
    })
}

fn has_pe_signature(bytes: &[u8]) -> bool {
    if bytes.len() < 64 || !bytes.starts_with(b"MZ") {
        return false;
    }
    let end = bytes.len().min(256);
    bytes[64..end].windows(4).any(|window| window == b"PE\0\0")
}

fn has_ne_signature(bytes: &[u8]) -> bool {
    if bytes.len() < 64 || !bytes.starts_with(b"MZ") {
        return false;
    }
    let end = bytes.len().min(256);
    bytes[64..end].windows(2).any(|window| window == b"NE")
}

fn is_dos_executable(bytes: &[u8]) -> bool {
    if bytes.len() < 26 || !bytes.starts_with(b"MZ") {
        return false;
    }
    let header = u16::from_le_bytes([bytes[24], bytes[25]]);
    (header & 0xffc0) == 0
}

fn is_bmp(bytes: &[u8]) -> bool {
    if bytes.len() < 18 || !bytes.starts_with(b"BM") || bytes[6..10].iter().any(|byte| *byte != 0) {
        return false;
    }
    let header = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    matches!(header, 12 | 40 | 52 | 56 | 64 | 108 | 124)
}

fn elf_description(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 18 {
        let e_type = if bytes[5] == 2 {
            u16::from_be_bytes([bytes[16], bytes[17]])
        } else {
            u16::from_le_bytes([bytes[16], bytes[17]])
        };
        if e_type == 1 {
            return "código de objeto";
        }
        if e_type == 4 {
            return "datos de cierre inesperado de programa";
        }
    }
    "ejecutable"
}

fn classify_content(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x7fELF") {
        return elf_description(bytes);
    }
    if bytes.starts_with(b"MZ") {
        return pe_label(bytes, "");
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "imagen PNG";
    }
    if bytes.starts_with(b"\xff\xd8") {
        return "imagen JPEG";
    }
    if bytes.starts_with(b"GIF8") {
        return "imagen GIF";
    }
    if bytes.starts_with(b"RIFF") && bytes.len() >= 12 {
        let format = &bytes[8..12];
        if format == b"WEBP" {
            return "imagen WebP";
        }
        if format == b"WAVE" {
            return "sonido WAV";
        }
        if format == b"AVI " {
            return "vídeo AVI";
        }
    }
    if is_bmp(bytes) {
        return "imagen BMP de Windows";
    }
    if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
        return "imagen TIFF";
    }
    if bytes.starts_with(b"\x00\x00\x01\x00") {
        return "icono de Windows";
    }
    if bytes.starts_with(b"icns") {
        return "icono de OS X";
    }
    if (bytes.len() >= 16 && bytes.starts_with(b"AT&TFORM") && &bytes[12..16] == b"DJVU")
        || (bytes.len() >= 12 && bytes.starts_with(b"FORM") && &bytes[8..12] == b"DJVU")
    {
        return "imagen DjVu";
    }
    if bytes.starts_with(b"8BPS") {
        return "imagen de Photoshop";
    }
    if bytes.starts_with(b"gimp xcf ") {
        return "imagen del GIMP";
    }
    if bytes.starts_with(b"%!") || bytes.starts_with(b"\x04%!") {
        let eps_offset = if bytes.starts_with(b"%!") { 15 } else { 16 };
        if bytes.len() >= eps_offset + 3 && &bytes[eps_offset..eps_offset + 3] == b"EPS" {
            return "imagen EPS";
        }
        return "documento PostScript";
    }
    if bytes.starts_with(b"\xc5\xd0\xd3\xc6") {
        return "imagen EPS";
    }
    if bytes.starts_with(b"{\\rtf") {
        return "documento RTF";
    }
    let pdf_window = &bytes[..bytes.len().min(1024)];
    if pdf_window.windows(5).any(|window| window == b"%PDF-") {
        return "documento PDF";
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return "archivador Zip";
    }
    if bytes.starts_with(b"\x1f\x8b") {
        return "archivador GZIP";
    }
    if bytes.starts_with(b"\xfd7zXZ\x00") {
        return "archivador XZ";
    }
    if bytes.starts_with(b"BZh") {
        return "archivador BZIP2";
    }
    if bytes.starts_with(b"\x28\xb5\x2f\xfd") {
        return "archivador Zstandard";
    }
    if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return "archivador 7-zip";
    }
    if bytes.starts_with(b"Rar!") {
        return "archivador RAR";
    }
    if bytes.len() >= 262 && &bytes[257..262] == b"ustar" {
        return "archivador Tar";
    }
    if bytes.starts_with(b"OggS") {
        return "archivo multimedia Ogg";
    }
    if bytes.starts_with(b"fLaC") {
        return "sonido FLAC";
    }
    if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2
            && bytes[0] == 0xff
            && matches!(bytes[1], 0xfa | 0xfb | 0xf3 | 0xf2 | 0xe3 | 0xe2))
    {
        return "sonido MP3";
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"qt  " {
            return "vídeo QuickTime";
        }
        if brand == b"M4A " || brand == b"M4B " {
            return "sonido MPEG-4";
        }
        if brand.starts_with(b"3gp") {
            return "archivo multimedia 3GPP";
        }
        if brand == b"heic"
            || brand == b"heix"
            || brand == b"hevc"
            || brand == b"hevx"
            || brand == b"mif1"
            || brand == b"msf1"
        {
            return "imagen HEIF";
        }
        if brand == b"avif" || brand == b"avis" {
            return "imagen AVIF";
        }
        return "vídeo MPEG-4";
    }
    if bytes.starts_with(b"\x1a\x45\xdf\xa3") {
        let head = &bytes[..bytes.len().min(75)];
        if head.windows(4).any(|window| window == b"webm") {
            return "vídeo WebM";
        }
        return "vídeo Matroska";
    }
    if bytes.starts_with(b"MThd") {
        return "sonido MIDI";
    }
    if bytes.len() >= 12 && bytes.starts_with(b"FORM") && &bytes[8..12] == b"AIFF" {
        return "sonido AIFF/Amiga/Mac";
    }
    if bytes.starts_with(b"wOFF") {
        return "tipo de letra WOFF";
    }
    if bytes.starts_with(b"wOF2") {
        return "tipo de letra WOFF2";
    }
    if bytes.starts_with(b"\x00\x01\x00\x00") {
        return "tipo de letra TrueType";
    }
    if bytes.starts_with(b"OTTO") {
        return "tipo de letra OpenType";
    }
    if bytes.starts_with(b"SQLite format 3\x00") {
        return "base de datos SQLite3";
    }
    if bytes.starts_with(b"\x00asm") {
        return "módulo binario de WASM";
    }
    if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return "almacenamiento de documentos compuestos OLE2";
    }
    if bytes.starts_with(b"!<arch>\ndebian-binary") {
        return "paquete de Debian";
    }
    if bytes.starts_with(b"!<arch>") || bytes.starts_with(b"<ar>") {
        return "archivador AR";
    }
    if bytes.starts_with(b"LZIP") {
        return "archivador Lzip";
    }
    if bytes.starts_with(b"Core\x01") || bytes.starts_with(b"Core\x02") {
        return "datos de cierre inesperado de programa";
    }
    if bytes.starts_with(b"\xed\xab\xee\xdb") {
        return "paquete RPM";
    }
    if bytes.starts_with(b"\xde\x12\x04\x95") || bytes.starts_with(b"\x95\x04\x12\xde") {
        return "mensajes traducidos (legibles por máquinas)";
    }
    if bytes.starts_with(b"\xca\xfe\xba\xbe") {
        return "clase de Java";
    }
    if bytes.starts_with(b"\x04\x22\x4d\x18") {
        return "archivador LZ4";
    }
    if bytes.starts_with(b"\x1f\x9d") {
        return "archivo comprimido de Unix";
    }
    let head_lower = first_256_lower(bytes);
    let php_window = &bytes[..bytes.len().min(64)];
    if php_window.windows(5).any(|window| window == b"<?php") {
        return "secuencia de órdenes en PHP";
    }
    if head_lower.contains("-//oasis//dtd docbook xml")
        || head_lower.contains("-//kde//dtd docbook xml")
    {
        return "documento DocBook";
    }
    if head_lower.contains("<its") {
        return "archivo de traducción ITS";
    }
    if head_lower.contains("<!doctype svg") || head_lower.contains("<svg") {
        return "imagen SVG";
    }
    if head_lower.contains("<interface") {
        return "documento de interfaz de GTK Builder";
    }
    if head_lower.contains("<ui ") {
        return "documento de interfaz de Qt Designer";
    }
    if head_lower.contains("<!doctype html")
        || head_lower.contains("<html")
        || head_lower.contains("<head")
        || head_lower.contains("<title")
        || head_lower.contains("<script")
        || bytes.starts_with(b"<!--")
        || head_lower.starts_with("<body")
        || head_lower.starts_with("<h1")
    {
        return "documento HTML";
    }
    if bytes.starts_with(b"<?xml") {
        return "documento XML";
    }
    if bytes.starts_with(b"%YAML") {
        return "documento YAML";
    }
    if bytes.starts_with(b"1")
        && bytes[..bytes.len().min(256)]
            .windows(5)
            .any(|window| window == b" --> ")
    {
        return "subtítulos SubRip";
    }
    if let Some(kind) = parse_shebang(bytes) {
        return shebang_description(kind);
    }
    if has_header_line(bytes, DBUS_HEADERS) {
        return "archivo de servicio de D-Bus";
    }
    if has_header_line(bytes, SYSTEMD_HEADERS) {
        return "archivo de unidad de Systemd";
    }
    if bytes.starts_with(b"/*") || bytes.starts_with(b"//") || bytes.starts_with(b"#include") {
        return "código fuente en C";
    }
    if head_lower.contains("use strict")
        || head_lower.contains("use warnings")
        || head_lower.contains("use test::")
        || head_lower.contains("use diagnostics")
        || head_lower.contains("\n=pod")
        || head_lower.contains("\n=head1 name")
        || head_lower.contains("\n=head1 description")
        || head_lower.contains("begin {")
    {
        return "secuencia de órdenes en Perl";
    }
    if bytes.contains(&0) {
        return "desconocido";
    }
    "documento de texto sin formato"
}

fn parse_shebang(bytes: &[u8]) -> Option<ShebangKind> {
    if !bytes.starts_with(b"#!") {
        return None;
    }
    let line_end = bytes
        .iter()
        .position(|byte| *byte == b'\n' || *byte == b'\r')
        .unwrap_or(bytes.len())
        .min(256);
    let line = String::from_utf8_lossy(&bytes[2..line_end]);
    let mut tokens = line.split_whitespace();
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
    let lower = base.to_ascii_lowercase();
    if lower == "python3" || lower.starts_with("python3.") || lower == "pypy3" {
        return Some(ShebangKind::Python3);
    }
    if lower == "python" || lower.starts_with("python2") || lower == "pypy" {
        return Some(ShebangKind::Python);
    }
    if matches!(
        lower.as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash"
    ) {
        return Some(ShebangKind::Shell);
    }
    if lower == "csh" || lower == "tcsh" {
        return Some(ShebangKind::Csh);
    }
    if lower == "fish" {
        return Some(ShebangKind::Fish);
    }
    if lower == "perl" || lower.starts_with("perl5") {
        return Some(ShebangKind::Perl);
    }
    if lower == "ruby" {
        return Some(ShebangKind::Ruby);
    }
    if lower == "php" {
        return Some(ShebangKind::Php);
    }
    if lower == "lua" || lower.starts_with("lua5") || lower == "luajit" {
        return Some(ShebangKind::Lua);
    }
    None
}

fn interpreter_basename(command: &str) -> &str {
    let command = command.trim_matches(['"', '\'']);
    command.rsplit('/').next().unwrap_or(command)
}

fn shebang_description(kind: ShebangKind) -> &'static str {
    match kind {
        ShebangKind::Python => "secuencia de órdenes en Python",
        ShebangKind::Python3 => "secuencia de órdenes en Python 3",
        ShebangKind::Shell => "secuencia de órdenes de consola",
        ShebangKind::Csh => "secuencia de órdenes de consola en C",
        ShebangKind::Fish => "secuencia de órdenes de consola Fish",
        ShebangKind::Perl => "secuencia de órdenes en Perl",
        ShebangKind::Ruby => "secuencia de órdenes en Ruby",
        ShebangKind::Php => "secuencia de órdenes en PHP",
        ShebangKind::Lua => "secuencia de órdenes en Lua",
    }
}

fn sniff_cache() -> &'static Mutex<SniffCache> {
    static CACHE: OnceLock<Mutex<SniffCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(SniffCache {
            entries: HashMap::new(),
            order: VecDeque::new(),
        })
    })
}

fn cache_key_for_entry(entry: &Entry) -> CacheKey {
    CacheKey {
        path: entry.path.clone(),
        modified: entry.modified,
        size: entry.size,
    }
}

fn cache_lookup_entry(entry: &Entry) -> Option<&'static str> {
    let key = cache_key_for_entry(entry);
    let cache = sniff_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.entries.get(&key).copied()
}

fn cache_store_entry(entry: &Entry, label: &'static str) {
    let key = cache_key_for_entry(entry);
    let mut cache = sniff_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.entries.insert(key.clone(), label).is_some() {
        return;
    }
    cache.order.push_back(key);
    while cache.order.len() > SNIFF_CACHE_LIMIT {
        let Some(oldest) = cache.order.pop_front() else {
            break;
        };
        cache.entries.remove(&oldest);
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

    fn write_file(root: &Path, relative: &str, content: &[u8]) -> PathBuf {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            stdfs::create_dir_all(parent).unwrap();
        }
        stdfs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn labels_describe_documents_code_and_configs() {
        let root = temp_dir("docs");
        let cases: &[(&str, &str, &str)] = &[
            ("nota.txt", "hola\n", "documento de texto sin formato"),
            ("informe.pdf", "%PDF-1.4\n", "documento PDF"),
            ("datos.json", "{\"a\":1}\n", "documento JSON"),
            ("config.yaml", "a: 1\n", "documento YAML"),
            ("config.yml", "a: 1\n", "documento YAML"),
            ("config.toml", "a = 1\n", "documento TOML"),
            ("README.md", "# Hola\n", "documento Markdown"),
            ("pagina.html", "<html></html>\n", "documento HTML"),
            ("datos.csv", "a,b\n", "documento CSV"),
            ("datos.tsv", "a\tb\n", "documento TSV"),
            (
                "doc.xml",
                "<?xml version=\"1.0\"?>\n<a/>\n",
                "documento XML",
            ),
            ("doc.doc", "hola\n", "Documento de Microsoft Word"),
            ("doc.docx", "hola\n", "Documento de Microsoft Word"),
            ("doc.odt", "hola\n", "Texto OpenDocument"),
            ("hoja.xls", "hola\n", "Hoja de cálculo de Microsoft Excel"),
            ("hoja.xlsx", "hola\n", "Hoja de cálculo de Microsoft Excel"),
            ("hoja.ods", "hola\n", "Hoja de cálculo OpenDocument"),
            ("pres.ppt", "hola\n", "Presentación de Microsoft PowerPoint"),
            (
                "pres.pptx",
                "hola\n",
                "Presentación de Microsoft PowerPoint",
            ),
            ("pres.odp", "hola\n", "Presentación OpenDocument"),
            ("fuente.c", "int x;\n", "código fuente en C"),
            ("fuente.h", "int x;\n", "cabecera de código fuente en C"),
            ("fuente.cpp", "int x;\n", "código fuente en C++"),
            ("fuente.hpp", "int x;\n", "cabecera de código fuente en C++"),
            ("fuente.C", "int x;\n", "código fuente en C++"),
            ("app.py", "print(1)\n", "secuencia de órdenes en Python"),
            ("app.pyi", "x: int\n", "secuencia de órdenes en Python 3"),
            ("app.rs", "fn main() {}\n", "código fuente en Rust"),
            ("main.go", "package main\n", "código fuente en Go"),
            ("Main.java", "class Main {}\n", "código fuente en Java"),
            ("app.js", "console.log(1)\n", "programa en JavaScript"),
            ("app.ts", "const x = 1;\n", "catálogo de mensajes"),
            ("app.tsx", "const x = 1;\n", "Tiled tileset files"),
            (
                "app.jsx",
                "const x = 1;\n",
                "documento de texto sin formato",
            ),
            ("app.rb", "puts 1\n", "secuencia de órdenes en Ruby"),
            ("app.php", "<?php echo 1;\n", "secuencia de órdenes en PHP"),
            ("app.lua", "print(1)\n", "secuencia de órdenes en Lua"),
            ("app.pl", "print 1;\n", "secuencia de órdenes en Perl"),
            ("App.kt", "fun main() {}\n", "código fuente en Kotlin"),
            ("App.scala", "object A\n", "código fuente en Scala"),
            ("App.cs", "class A {}\n", "código fuente en C#"),
            ("app.dart", "void main() {}\n", "código fuente Dart"),
            ("app.m", "int main() {}\n", "código fuente en Objective-C"),
            (
                "app.mm",
                "int main() {}\n",
                "código fuente en Objective-C++",
            ),
            ("consulta.sql", "select 1;\n", "código SQL"),
            (
                "cambio.diff",
                "--- a\n+++ b\n",
                "diferencias entre archivos",
            ),
            ("config.conf", "a=1\n", "documento de texto sin formato"),
            ("config.ini", "[a]\nb=1\n", "documento de texto sin formato"),
            ("config.cfg", "a=1\n", "documento de texto sin formato"),
            (
                "app.desktop",
                "[Desktop Entry]\nName=App\n",
                "entrada de escritorio",
            ),
            (
                "unidad.socket",
                "[Socket]\n",
                "archivo de unidad de Systemd",
            ),
            ("tarea.timer", "[Timer]\n", "archivo de unidad de Systemd"),
            (".gitignore", "target/\n", "documento de texto sin formato"),
            (
                ".gitattributes",
                "* text=auto\n",
                "documento de texto sin formato",
            ),
            (
                ".gitmodules",
                "[submodule \"x\"]\n",
                "documento de texto sin formato",
            ),
            (".gitlab-ci.yml", "stages:\n  - test\n", "documento YAML"),
            (
                ".clang-format",
                "BasedOnStyle: LLVM\n",
                "documento de texto sin formato",
            ),
            (
                ".editorconfig",
                "root = true\n",
                "documento de texto sin formato",
            ),
        ];
        for (relative, content, expected) in cases {
            let path = write_file(&root, relative, content.as_bytes());
            let entry = entry_for(&path);
            assert_eq!(
                describe_entry_details(&entry),
                *expected,
                "details: {relative}"
            );
            assert_eq!(
                describe_entry_details_quick(&entry),
                *expected,
                "quick: {relative}"
            );
            assert_eq!(describe_entry(&entry), *expected, "entry: {relative}");
        }

        let xml_conf = write_file(&root, "ajustes.conf", b"<?xml version=\"1.0\"?>\n<a/>\n");
        assert_eq!(
            describe_entry_details(&entry_for(&xml_conf)),
            "documento XML"
        );

        let python3 = write_file(&root, "script3.py", b"#!/usr/bin/env python3\nprint(1)\n");
        let python3_entry = entry_for(&python3);
        assert_eq!(
            describe_entry_details(&python3_entry),
            "secuencia de órdenes en Python 3"
        );
        assert_eq!(
            describe_entry_details_quick(&python3_entry),
            "secuencia de órdenes en Python 3"
        );

        let shell_script = write_file(&root, "run.sh", b"#!/bin/sh\necho ok\n");
        assert_eq!(
            describe_entry_details(&entry_for(&shell_script)),
            "secuencia de órdenes de consola"
        );

        let bash_script = write_file(&root, "run.bash", b"#!/bin/bash\necho ok\n");
        assert_eq!(
            describe_entry_details(&entry_for(&bash_script)),
            "secuencia de órdenes de consola"
        );

        let bash_text = write_file(&root, "notas.bash", b"hola\n");
        assert_eq!(
            describe_entry_details(&entry_for(&bash_text)),
            "documento de texto sin formato"
        );

        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn labels_describe_media_archives_and_executables() {
        let root = temp_dir("media");
        let cases: &[(&str, &str)] = &[
            ("foto.png", "imagen PNG"),
            ("foto.jpg", "imagen JPEG"),
            ("foto.gif", "imagen GIF"),
            ("foto.webp", "imagen WebP"),
            ("icono.svg", "imagen SVG"),
            ("foto.bmp", "imagen BMP de Windows"),
            ("icono.ico", "icono de Windows"),
            ("foto.tif", "imagen TIFF"),
            ("foto.heic", "imagen HEIF"),
            ("foto.psd", "imagen de Photoshop"),
            ("foto.xcf", "imagen del GIMP"),
            ("foto.ppm", "imagen PPM"),
            ("foto.xpm", "imagen XPM"),
            ("foto.pcx", "imagen PCX"),
            ("foto.tga", "imagen TGA"),
            ("foto.dng", "negativo DNG de Adobe"),
            ("foto.arw", "imagen en bruto ARW de Sony"),
            ("foto.nef", "imagen en bruto NEF de Nikon"),
            ("foto.cr2", "imagen en bruto CR2 de Canon"),
            ("foto.raw", "imagen en bruto de Panasonic"),
            ("audio.mp3", "sonido MP3"),
            ("audio.flac", "sonido FLAC"),
            ("audio.ogg", "sonido Ogg"),
            ("audio.oga", "sonido Ogg"),
            ("audio.opus", "sonido Ogg"),
            ("audio.wav", "sonido WAV"),
            ("audio.m4a", "sonido MPEG-4"),
            ("audio.aac", "sonido AAC"),
            ("audio.mid", "sonido MIDI"),
            ("audio.wma", "sonido de Windows Media"),
            ("audio.aiff", "sonido AIFF/Amiga/Mac"),
            ("audio.mka", "sonido Matroska"),
            ("video.mp4", "vídeo MPEG-4"),
            ("video.mkv", "vídeo Matroska"),
            ("video.avi", "vídeo AVI"),
            ("video.mov", "vídeo QuickTime"),
            ("video.webm", "vídeo WebM"),
            ("video.wmv", "vídeo de Windows Media"),
            ("video.flv", "vídeo Flash"),
            ("video.mpeg", "vídeo MPEG"),
            ("video.ogv", "vídeo Ogg"),
            ("video.3gp", "archivo multimedia 3GPP"),
            ("video.3g2", "archivo multimedia 3GPP2"),
            ("video.m2ts", "flujo de transporte MPEG-2"),
            ("video.ogm", "vídeo OGM"),
            ("video.asf", "vídeo ASF"),
            ("sub.srt", "subtítulos SubRip"),
            ("sub.vtt", "subtítulos WebVTT"),
            ("sub.ass", "subtítulos SSA"),
            ("sub.ssa", "subtítulos SSA"),
            ("sub.sub", "subtítulos de MicroDVD"),
            ("sub.sami", "subtítulos SAMI"),
            ("fuente.ttf", "tipo de letra TrueType"),
            ("fuente.otf", "tipo de letra OpenType"),
            ("fuente.woff", "tipo de letra WOFF"),
            ("fuente.woff2", "tipo de letra WOFF2"),
            ("fuente.ttc", "colección tipográfica"),
            ("fuente.pfb", "tipo de letra PostScript Type-1"),
            ("fuente.afm", "métricas tipográficas de Adobe"),
            ("paquete.zip", "archivador Zip"),
            ("paquete.7z", "archivador 7-zip"),
            ("paquete.rar", "archivador RAR"),
            ("paquete.tar", "archivador Tar"),
            ("paquete.gz", "archivador GZIP"),
            ("paquete.tgz", "archivador TAR (comprimido con GZIP)"),
            ("paquete.tar.gz", "archivador TAR (comprimido con GZIP)"),
            ("paquete.xz", "archivador XZ"),
            ("paquete.txz", "archivador TAR (comprimido con XZ)"),
            ("paquete.tar.xz", "archivador TAR (comprimido con XZ)"),
            ("paquete.bz2", "archivador BZIP2"),
            ("paquete.tbz2", "archivador TAR (comprimido con BZIP2)"),
            ("paquete.tar.bz2", "archivador TAR (comprimido con BZIP2)"),
            ("paquete.tbz", "archivador TAR (comprimido con BZIP1)"),
            ("paquete.zst", "archivador Zstandard"),
            ("paquete.tzst", "archivador TAR (comprimido con Zstandard)"),
            (
                "paquete.tar.zst",
                "archivador TAR (comprimido con Zstandard)",
            ),
            ("paquete.tar.lz4", "archivador TAR (comprimido con LZ4)"),
            ("paquete.lz4", "archivador LZ4"),
            ("paquete.lzma", "archivador LZMA"),
            ("paquete.tar.lzma", "archivador TAR (comprimido con LZMA)"),
            ("paquete.lz", "archivador Lzip"),
            ("paquete.Z", "archivo comprimido de Unix"),
            ("disco.iso", "imagen de CD en bruto"),
            ("disco.img", "imagen de disco en bruto"),
            ("disco.vmdk", "imagen de disco VMDK"),
            ("disco.vdi", "imagen de disco VDI"),
            ("disco.qcow2", "imagen de disco QCOW de QEMU"),
            ("disco.vhdx", "imagen de disco VHDX"),
            ("disco.dmg", "imagen de disco de Apple"),
            ("paquete.deb", "paquete de Debian"),
            ("paquete.rpm", "paquete RPM"),
            ("paquete.apk", "paquete de Android"),
            ("paquete.jar", "archivador de Java"),
            ("Main.class", "clase de Java"),
            ("app.appimage", "paquete de aplicación AppImage"),
            ("instalador.msi", "paquete de instalación de Windows"),
            (
                "instalador.msix",
                "paquete de la tienda de aplicaciones de Windows",
            ),
            ("caja.cab", "archivador Cabinet de Microsoft"),
            ("programa.exe", "Windows or DOS program"),
            ("programa.dll", "Windows or DOS program"),
            ("pantalla.scr", "Windows or DOS program"),
            ("panel.cpl", "Windows or DOS program"),
            ("controlador.drv", "Windows or DOS program"),
            ("programa.com", "Windows or DOS program"),
            ("firmware.efi", "Windows or EFI program"),
            ("control.ocx", "Windows or EFI program"),
            ("biblioteca.lib", "Windows or EFI program"),
            ("controlador.sys", "Windows or EFI program"),
            ("libfoo.so", "biblioteca compartida"),
            ("libfoo.so.1", "biblioteca compartida"),
            ("libfoo.so.1.2", "biblioteca compartida"),
            ("objeto.o", "código de objeto"),
            ("libfoo.a", "archivador AR"),
            ("modulo.wasm", "módulo binario de WASM"),
            ("respaldo.bak", "archivo de copia de respaldo"),
            ("viejo.old", "archivo de copia de respaldo"),
            ("nota.txt~", "archivo de copia de respaldo"),
            ("datos.sqlite3", "base de datos SQLite3"),
        ];
        for (relative, expected) in cases {
            let path = write_file(&root, relative, b"hola\n");
            let entry = entry_for(&path);
            assert_eq!(
                describe_entry_details(&entry),
                *expected,
                "details: {relative}"
            );
            assert_eq!(
                describe_entry_details_quick(&entry),
                *expected,
                "quick: {relative}"
            );
        }

        let pe = b"MZ\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x90\x80\x00\x00\x00PE\x00\x00";
        let pe_exe = write_file(&root, "real.exe", pe);
        let pe_entry = entry_for(&pe_exe);
        assert_eq!(
            describe_entry_details_quick(&pe_entry),
            "Windows or DOS program"
        );
        assert_eq!(describe_entry_details(&pe_entry), "Windows or EFI program");
        assert_eq!(
            describe_entry_details_quick(&pe_entry),
            "Windows or EFI program"
        );
        let pe_unknown = write_file(&root, "binario.dat", pe);
        assert_eq!(
            describe_entry_details(&entry_for(&pe_unknown)),
            "Windows or EFI program"
        );

        let mz = write_file(&root, "dos.exe", b"MZ\x90\x90hola\n");
        assert_eq!(
            describe_entry_details(&entry_for(&mz)),
            "Windows or DOS program"
        );

        let mut mz_long = [0u8; 104];
        mz_long[0..2].copy_from_slice(b"MZ");
        let dos_exe = write_file(&root, "dos_largo.exe", &mz_long);
        let dos_exe_entry = entry_for(&dos_exe);
        assert_eq!(
            describe_entry_details_quick(&dos_exe_entry),
            "Windows or DOS program"
        );
        assert_eq!(describe_entry_details(&dos_exe_entry), "DOS executable");
        assert_eq!(
            describe_entry_details_quick(&dos_exe_entry),
            "DOS executable"
        );
        let dos_dll = write_file(&root, "dos_largo.dll", &mz_long);
        let dos_dll_entry = entry_for(&dos_dll);
        assert_eq!(
            describe_entry_details(&dos_dll_entry),
            "Windows or DOS program"
        );
        assert_eq!(
            describe_entry_details_quick(&dos_dll_entry),
            "Windows or DOS program"
        );
        let dos_no_ext = write_file(&root, "dosexec", &mz_long);
        let dos_no_ext_entry = entry_for(&dos_no_ext);
        assert_eq!(describe_entry_details(&dos_no_ext_entry), "DOS executable");
        assert_eq!(
            describe_entry_details_quick(&dos_no_ext_entry),
            "DOS executable"
        );

        let mut ne = [0u8; 86];
        ne[0..2].copy_from_slice(b"MZ");
        ne[64..66].copy_from_slice(b"NE");
        let ne_exe = write_file(&root, "ne.exe", &ne);
        let ne_entry = entry_for(&ne_exe);
        assert_eq!(describe_entry_details(&ne_entry), "16-bit Windows program");
        assert_eq!(
            describe_entry_details_quick(&ne_entry),
            "16-bit Windows program"
        );
        let ne_scr = write_file(&root, "ne.scr", &ne);
        let ne_scr_entry = entry_for(&ne_scr);
        assert_eq!(
            describe_entry_details(&ne_scr_entry),
            "16-bit Windows program"
        );
        assert_eq!(
            describe_entry_details_quick(&ne_scr_entry),
            "16-bit Windows program"
        );
        let pe_scr = write_file(&root, "pe.scr", pe);
        let pe_scr_entry = entry_for(&pe_scr);
        assert_eq!(
            describe_entry_details(&pe_scr_entry),
            "Windows or EFI program"
        );
        assert_eq!(
            describe_entry_details_quick(&pe_scr_entry),
            "Windows or EFI program"
        );

        let mut core = [0u8; 64];
        core[0..4].copy_from_slice(b"\x7fELF");
        core[4] = 2;
        core[5] = 1;
        core[16] = 4;
        let core_path = write_file(&root, "volcado", &core);
        assert_eq!(
            describe_entry_details(&entry_for(&core_path)),
            "datos de cierre inesperado de programa"
        );
        let wasm_path = write_file(&root, "modulo", b"\x00asm\x01\x00\x00\x00");
        assert_eq!(
            describe_entry_details(&entry_for(&wasm_path)),
            "módulo binario de WASM"
        );
        let rtf_path = write_file(&root, "texto", b"{\\rtf1\\ansi hola}");
        assert_eq!(
            describe_entry_details(&entry_for(&rtf_path)),
            "documento RTF"
        );
        let ps_path = write_file(&root, "postscript", b"%!PS-Adobe-3.0\n");
        assert_eq!(
            describe_entry_details(&entry_for(&ps_path)),
            "documento PostScript"
        );
        let eps_path = write_file(&root, "vector", b"%!PS-Adobe-3.0 EPSF-3.0\n");
        assert_eq!(describe_entry_details(&entry_for(&eps_path)), "imagen EPS");
        let ar_path = write_file(&root, "archivo_ar", b"!<arch>\nhola");
        assert_eq!(
            describe_entry_details(&entry_for(&ar_path)),
            "archivador AR"
        );
        let lzip_path = write_file(&root, "comprimido_lz", b"LZIP\x01\x00\x00\x00\x00");
        assert_eq!(
            describe_entry_details(&entry_for(&lzip_path)),
            "archivador Lzip"
        );
        let srt_path = write_file(
            &root,
            "subtitulo",
            b"1\n00:00:01,000 --> 00:00:02,000\nhola\n",
        );
        assert_eq!(
            describe_entry_details(&entry_for(&srt_path)),
            "subtítulos SubRip"
        );
        let djvu_path = write_file(&root, "escaneo", b"AT&TFORM\x00\x00\x00\x00DJVU\x00\x00");
        assert_eq!(
            describe_entry_details(&entry_for(&djvu_path)),
            "imagen DjVu"
        );
        let icns_path = write_file(&root, "icono_mac", b"icns\x00\x00\x00\x00");
        assert_eq!(
            describe_entry_details(&entry_for(&icns_path)),
            "icono de OS X"
        );

        let mut elf = [0u8; 64];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[16] = 3;
        let elf_path = write_file(&root, "binario", &elf);
        let elf_entry = entry_for(&elf_path);
        assert_eq!(describe_entry_details(&elf_entry), "ejecutable");
        stdfs::set_permissions(&elf_path, stdfs::Permissions::from_mode(0o755)).unwrap();
        let elf_entry = entry_for(&elf_path);
        assert_eq!(describe_entry_details_quick(&elf_entry), "ejecutable");
        assert_eq!(describe_entry(&elf_entry), "ejecutable");

        let mut object = [0u8; 64];
        object[0..4].copy_from_slice(b"\x7fELF");
        object[4] = 2;
        object[5] = 1;
        object[16] = 1;
        let object_path = write_file(&root, "objeto", &object);
        assert_eq!(
            describe_entry_details(&entry_for(&object_path)),
            "código de objeto"
        );

        let plain = write_file(&root, "notas", b"texto plano\n");
        assert_eq!(
            describe_entry_details(&entry_for(&plain)),
            "documento de texto sin formato"
        );
        let executable_text = write_file(&root, "lanzador", b"texto plano\n");
        stdfs::set_permissions(&executable_text, stdfs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            describe_entry_details(&entry_for(&executable_text)),
            "documento de texto sin formato"
        );

        let empty = write_file(&root, "vacio.txt", b"");
        assert_eq!(
            describe_entry_details(&entry_for(&empty)),
            "documento vacío"
        );
        assert_eq!(
            describe_entry_details_quick(&entry_for(&empty)),
            "documento vacío"
        );

        let png = write_file(&root, "imagen", b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00");
        assert_eq!(describe_entry_details(&entry_for(&png)), "imagen PNG");
        let zip = write_file(&root, "archivo", b"PK\x03\x04\x00\x00\x00\x00");
        assert_eq!(describe_entry_details(&entry_for(&zip)), "archivador Zip");
        let pdf = write_file(&root, "documento", b"%PDF-1.4\n%\x00");
        assert_eq!(describe_entry_details(&entry_for(&pdf)), "documento PDF");
        let binary = write_file(&root, "datos.bin", b"\x00\x01\x02\x03");
        assert_eq!(describe_entry_details(&entry_for(&binary)), "desconocido");

        let folder = root.join("carpeta");
        stdfs::create_dir_all(&folder).unwrap();
        assert_eq!(describe_entry(&entry_for(&folder)), "carpeta");
        assert_eq!(describe_entry_quick(&entry_for(&folder)), "carpeta");

        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn thunar_in_files_follow_gio_and_never_say_plantilla() {
        let root = temp_dir("thunar-in");
        let cases: &[(&str, &str, &str)] = &[
            (
                "org.xfce.thunar.policy.in.in",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<policyconfig/>\n",
                "documento XML",
            ),
            (
                "org.xfce.thunar.appdata.xml.in",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<component/>\n",
                "documento XML",
            ),
            (
                "thunar-uca/uca.xml.in",
                "<?xml version=\"1.0\"?>\n<actions/>\n",
                "documento XML",
            ),
            (
                "xfce-revision.h.in",
                "/*\n * header\n */\n#ifndef X_H\n#define X_H\n#define V \"@V@\"\n#endif\n",
                "código fuente en C",
            ),
            (
                "org.xfce.Thunar.service.in",
                "[D-BUS Service]\nName=org.xfce.Thunar\nExec=@bindir@/Thunar\n",
                "archivo de servicio de D-Bus",
            ),
            (
                "org.xfce.Thunar.FileManager1.service.in",
                "[D-BUS Service]\nName=org.xfce.Thunar.FileManager1\n",
                "archivo de servicio de D-Bus",
            ),
            (
                "thunar.service.in",
                "[Unit]\nDescription=Thunar file manager\n[Service]\nExecStart=@bindir@/Thunar --daemon\n",
                "archivo de unidad de Systemd",
            ),
            (
                "thunar.desktop.in",
                "[Desktop Entry]\nName=Thunar File Manager\nType=Application\n",
                "documento de texto sin formato",
            ),
            (
                "thunar-bulk-rename.desktop.in",
                "[Desktop Entry]\nName=Bulk Rename\nType=Application\n",
                "documento de texto sin formato",
            ),
            (
                "meson.build",
                "project('thunar', 'c')\n",
                "código fuente en Meson",
            ),
            (
                "meson_options.txt",
                "option('x', type: 'boolean')\n",
                "código fuente en Meson",
            ),
            ("README.md", "# Thunar\n", "documento Markdown"),
            ("README", "Thunar readme\n", "documento README"),
            ("docs/README.gtkrc", "readme\n", "documento README"),
            ("AUTHORS", "Juan\n", "lista de autores"),
            ("COPYING", "GPL\n", "términos de licencia"),
            ("COPYING.LIB", "LGPL\n", "Windows or EFI program"),
            (".gitlab-ci.yml", "stages:\n  - test\n", "documento YAML"),
            (
                ".clang-format",
                "BasedOnStyle: LLVM\n",
                "documento de texto sin formato",
            ),
            (
                ".gcc-analyzer-false-positives",
                "foo\n",
                "documento de texto sin formato",
            ),
            (
                ".scan-build-false-positives",
                "foo\n",
                "documento de texto sin formato",
            ),
            (
                ".git-blame-ignore-revs",
                "# comment\nabc\n",
                "documento de texto sin formato",
            ),
            ("FAQ", "preguntas\n", "documento de texto sin formato"),
            ("HACKING", "como\n", "documento de texto sin formato"),
            ("NEWS", "novedades\n", "documento de texto sin formato"),
            ("THANKS", "gracias\n", "documento de texto sin formato"),
            (
                "ChangeLog.gio-migration",
                "cambios\n",
                "documento de texto sin formato",
            ),
            ("ChangeLog", "cambios\n", "documento de registro de cambios"),
            (
                "its/xfce.its",
                "<?xml version=\"1.0\"?>\n<its:rules version=\"2.0\"/>\n",
                "archivo de traducción ITS",
            ),
            (
                "thunar/thunar-uca-editor.ui",
                "<?xml version=\"1.0\"?>\n<interface><object class=\"GtkWindow\"/></interface>\n",
                "documento de interfaz de GTK Builder",
            ),
            (
                "po/es.po",
                "msgid \"x\"\nmsgstr \"y\"\n",
                "archivo de traducción",
            ),
            (
                "thunar/thunar-file.c",
                "#include <stdio.h>\n",
                "código fuente en C",
            ),
            (
                "thunar/thunar-file.h",
                "#ifndef X_H\n#define X_H\n#endif\n",
                "cabecera de código fuente en C",
            ),
            (
                "Makefile.in",
                "all:\n\techo ok\n",
                "archivo de generación Makefile",
            ),
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.10)\n",
                "código fuente en CMake",
            ),
        ];
        for (relative, content, expected) in cases {
            let path = write_file(&root, relative, content.as_bytes());
            let entry = entry_for(&path);
            let details = describe_entry_details(&entry);
            let quick = describe_entry_details_quick(&entry);
            assert_eq!(details, *expected, "details: {relative}");
            assert_eq!(quick, *expected, "quick: {relative}");
            assert_eq!(describe_entry(&entry), *expected, "status: {relative}");
            if relative.ends_with(".in") {
                assert!(!details.contains("plantilla"), "details: {relative}");
                assert!(!quick.contains("plantilla"), "quick: {relative}");
            }
        }

        let docbook = write_file(
            &root,
            "docs/reference/thunarx/thunarx-docs.xml.in",
            b"<?xml version=\"1.0\"?>\n<!DOCTYPE book PUBLIC \"-//OASIS//DTD DocBook XML V4.3//EN\" \"http://www.oasis-open.org/docbook/xml/4.3/docbookx.dtd\">\n<book/>\n",
        );
        let docbook_entry = entry_for(&docbook);
        assert_eq!(
            describe_entry_details_quick(&docbook_entry),
            "documento XML"
        );
        assert_eq!(describe_entry_details(&docbook_entry), "documento DocBook");
        assert_eq!(
            describe_entry_details_quick(&docbook_entry),
            "documento DocBook"
        );
        assert!(!describe_entry_details(&docbook_entry).contains("plantilla"));
        assert!(!describe_entry_details_quick(&docbook_entry).contains("plantilla"));

        let settings = write_file(&root, "thunar/thunar-settings", b"#!/bin/sh\necho ok\n");
        stdfs::set_permissions(&settings, stdfs::Permissions::from_mode(0o755)).unwrap();
        let settings_entry = entry_for(&settings);
        assert_eq!(
            describe_entry_details(&settings_entry),
            "secuencia de órdenes de consola"
        );
        assert_eq!(
            describe_entry_details_quick(&settings_entry),
            "secuencia de órdenes de consola"
        );

        let plain_in = write_file(&root, "ejemplo.conf.in", b"clave=valor\n");
        assert_eq!(
            describe_entry_details(&entry_for(&plain_in)),
            "documento de texto sin formato"
        );
        assert_eq!(
            describe_entry_details_quick(&entry_for(&plain_in)),
            "documento de texto sin formato"
        );
        let empty_in = write_file(&root, "vacio.in", b"");
        assert_eq!(
            describe_entry_details(&entry_for(&empty_in)),
            "documento vacío"
        );

        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn symlink_contexts_follow_thunar_rules() {
        let root = temp_dir("symlink");
        let target = root.join("destino.txt");
        stdfs::write(&target, b"hola").unwrap();
        let link = root.join("enlace");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let entry = entry_for(&link);
        let target_text = target.display().to_string();
        assert_eq!(describe_entry(&entry), format!("enlace a {target_text}"));
        assert_eq!(
            describe_entry_status(&entry),
            format!("enlace a {target_text}")
        );
        assert_eq!(
            describe_entry_details(&entry),
            format!("documento de texto sin formato (enlace a {target_text})")
        );
        assert_eq!(
            describe_entry_quick(&entry),
            format!("documento de texto sin formato (enlace a {target_text})")
        );
        assert_eq!(
            describe_entry_properties(&entry),
            "documento de texto sin formato (enlace)"
        );

        let md_target = root.join("guia.md");
        stdfs::write(&md_target, b"# Guia\n").unwrap();
        let md_link = root.join("guia_enlace");
        std::os::unix::fs::symlink(&md_target, &md_link).unwrap();
        let md_entry = entry_for(&md_link);
        assert_eq!(
            describe_entry_details(&md_entry),
            format!("documento Markdown (enlace a {})", md_target.display())
        );
        assert_eq!(
            describe_entry_details_quick(&md_entry),
            format!("documento Markdown (enlace a {})", md_target.display())
        );
        assert_eq!(
            describe_entry_properties(&md_entry),
            "documento Markdown (enlace)"
        );

        let relative_link = root.join("relativo");
        std::os::unix::fs::symlink("destino.txt", &relative_link).unwrap();
        let relative_entry = entry_for(&relative_link);
        assert_eq!(
            describe_entry_status(&relative_entry),
            "enlace a destino.txt"
        );
        assert_eq!(
            describe_entry_details(&relative_entry),
            "documento de texto sin formato (enlace a destino.txt)"
        );

        let folder = root.join("carpeta");
        stdfs::create_dir_all(&folder).unwrap();
        let folder_link = root.join("enlace_carpeta");
        std::os::unix::fs::symlink(&folder, &folder_link).unwrap();
        let folder_entry = entry_for(&folder_link);
        let folder_text = folder.display().to_string();
        assert_eq!(
            describe_entry_status(&folder_entry),
            format!("enlace a {folder_text}")
        );
        assert_eq!(
            describe_entry_details(&folder_entry),
            format!("carpeta (enlace a {folder_text})")
        );
        assert_eq!(
            describe_entry_details_quick(&folder_entry),
            format!("carpeta (enlace a {folder_text})")
        );
        assert_eq!(describe_entry_properties(&folder_entry), "carpeta (enlace)");

        let broken = root.join("roto");
        std::os::unix::fs::symlink(root.join("no-existe"), &broken).unwrap();
        let broken_entry = entry_for(&broken);
        assert_eq!(describe_entry(&broken_entry), "enlace roto");
        assert_eq!(describe_entry_status(&broken_entry), "enlace roto");
        assert_eq!(describe_entry_details(&broken_entry), "enlace roto");
        assert_eq!(describe_entry_quick(&broken_entry), "enlace roto");
        assert_eq!(describe_entry_properties(&broken_entry), "enlace roto");

        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn special_files_and_mount_points_use_gio_labels() {
        let root = temp_dir("special");
        let fifo = root.join("tubo");
        if let Ok(status) = std::process::Command::new("mkfifo").arg(&fifo).status()
            && status.success()
        {
            let entry = entry_for(&fifo);
            assert_eq!(entry.special, SpecialKind::Fifo);
            assert_eq!(describe_entry_details(&entry), "canalización");
            assert_eq!(describe_entry_details_quick(&entry), "canalización");
            assert_eq!(describe_entry_status(&entry), "canalización");
            assert_eq!(describe_entry_properties(&entry), "canalización");
        }

        let socket_path = root.join("zocalo");
        let listener = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
        let socket_entry = entry_for(&socket_path);
        assert_eq!(socket_entry.special, SpecialKind::Socket);
        assert_eq!(describe_entry_details(&socket_entry), "zócalo");
        assert_eq!(describe_entry_details_quick(&socket_entry), "zócalo");
        drop(listener);

        let normal = write_file(&root, "normal.txt", b"hola\n");
        let mut entry = entry_for(&normal);
        entry.special = SpecialKind::BlockDevice;
        assert_eq!(describe_entry_details(&entry), "dispositivo de bloques");
        entry.special = SpecialKind::CharDevice;
        assert_eq!(
            describe_entry_properties(&entry),
            "dispositivo de caracteres"
        );

        let root_entry = fs::entry_for(PathBuf::from("/"), "/".to_string(), String::new());
        assert_eq!(
            describe_entry_properties(&root_entry),
            "carpeta (punto de montaje)"
        );
        assert_eq!(describe_entry_status(&root_entry), "carpeta");

        let folder = root.join("carpeta");
        stdfs::create_dir_all(&folder).unwrap();
        assert_eq!(describe_entry_properties(&entry_for(&folder)), "carpeta");
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn service_and_ui_variants_resolve_by_content() {
        let root = temp_dir("variants");

        let systemd_service = write_file(
            &root,
            "sistema.service",
            b"[Unit]\nDescription=Demo\n[Service]\nExecStart=/bin/true\n",
        );
        let systemd_entry = entry_for(&systemd_service);
        assert_eq!(
            describe_entry_details_quick(&systemd_entry),
            "archivo de servicio de D-Bus"
        );
        assert_eq!(
            describe_entry_details(&systemd_entry),
            "archivo de unidad de Systemd"
        );
        assert_eq!(
            describe_entry_details_quick(&systemd_entry),
            "archivo de unidad de Systemd"
        );

        let dbus_service = write_file(
            &root,
            "org.example.App.service",
            b"[D-BUS Service]\nName=org.example.App\nExec=/bin/true\n",
        );
        let dbus_entry = entry_for(&dbus_service);
        assert_eq!(
            describe_entry_details(&dbus_entry),
            "archivo de servicio de D-Bus"
        );
        assert_eq!(
            describe_entry_details_quick(&dbus_entry),
            "archivo de servicio de D-Bus"
        );

        let gtk_ui = write_file(
            &root,
            "ventana.ui",
            b"<?xml version=\"1.0\"?>\n<interface><object class=\"GtkWindow\"/></interface>\n",
        );
        assert_eq!(
            describe_entry_details(&entry_for(&gtk_ui)),
            "documento de interfaz de GTK Builder"
        );

        let qt_ui = write_file(
            &root,
            "diseno.ui",
            b"<?xml version=\"1.0\"?>\n<ui version=\"4.0\"><class>Form</class></ui>\n",
        );
        assert_eq!(
            describe_entry_details(&entry_for(&qt_ui)),
            "documento de interfaz de Qt Designer"
        );

        let gettext_pot = write_file(&root, "mensajes.pot", b"msgid \"hola\"\nmsgstr \"\"\n");
        assert_eq!(
            describe_entry_details(&entry_for(&gettext_pot)),
            "plantilla de traducciones"
        );

        let mo = write_file(&root, "es.mo", b"\xde\x12\x04\x95\x00\x00\x00\x00");
        assert_eq!(
            describe_entry_details(&entry_for(&mo)),
            "mensajes traducidos (legibles por máquinas)"
        );

        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn quick_detection_uses_name_hints_and_cache() {
        let root = temp_dir("quick");

        let xml_unknown = write_file(&root, "raro.foo", b"<?xml version=\"1.0\"?>\n<root/>\n");
        let xml_entry = entry_for(&xml_unknown);
        assert_eq!(describe_entry_details_quick(&xml_entry), "desconocido");
        assert_eq!(describe_entry_details(&xml_entry), "documento XML");
        assert_eq!(describe_entry_details_quick(&xml_entry), "documento XML");

        let text_unknown = write_file(&root, "notas.zzz", b"texto plano\n");
        let text_entry = entry_for(&text_unknown);
        assert_eq!(describe_entry_details_quick(&text_entry), "desconocido");
        assert_eq!(
            describe_entry_details(&text_entry),
            "documento de texto sin formato"
        );
        assert_eq!(
            describe_entry_details_quick(&text_entry),
            "documento de texto sin formato"
        );

        let python3 = write_file(
            &root,
            "sin_extension",
            b"#!/usr/bin/env python3\nprint(1)\n",
        );
        stdfs::set_permissions(&python3, stdfs::Permissions::from_mode(0o755)).unwrap();
        let python3_entry = entry_for(&python3);
        assert_eq!(
            describe_entry_details_quick(&python3_entry),
            "secuencia de órdenes en Python"
        );
        assert_eq!(
            describe_entry_details(&python3_entry),
            "secuencia de órdenes en Python 3"
        );
        assert_eq!(
            describe_entry_details_quick(&python3_entry),
            "secuencia de órdenes en Python 3"
        );

        let binary_unknown = write_file(&root, "datos.pma", b"\x00\x01\x02\x03");
        let binary_entry = entry_for(&binary_unknown);
        assert_eq!(describe_entry_details_quick(&binary_entry), "desconocido");
        assert_eq!(describe_entry_details(&binary_entry), "desconocido");

        let bash_script = write_file(&root, "guion.bash", b"#!/bin/bash\necho ok\n");
        assert_eq!(
            describe_entry_details_quick(&entry_for(&bash_script)),
            "secuencia de órdenes de consola"
        );
        assert_eq!(
            describe_entry_details(&entry_for(&bash_script)),
            "secuencia de órdenes de consola"
        );

        let _ = stdfs::remove_dir_all(&root);
    }
}
