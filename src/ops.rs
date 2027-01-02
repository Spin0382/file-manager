use crate::archive::{self, ArchiveFormat};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn occupied(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn create_new_file(path: &Path, content: &[u8]) -> Result<(), std::io::Error> {
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(content)
}

fn free_fallback(dir: &Path, formatter: impl Fn(&str) -> String) -> String {
    let pid = std::process::id();
    let mut tag = pid.to_string();
    let mut extra = 1;
    loop {
        let candidate = formatter(&tag);
        if !occupied(&dir.join(&candidate)) {
            return candidate;
        }
        tag = format!("{pid}-{extra}");
        extra += 1;
    }
}

pub fn unique_name(dir: &Path, base: &str) -> String {
    if !occupied(&dir.join(base)) {
        return base.to_string();
    }
    for n in 2..10_000 {
        let candidate = format!("{base} ({n})");
        if !occupied(&dir.join(&candidate)) {
            return candidate;
        }
    }
    free_fallback(dir, |tag| format!("{base} ({tag})"))
}

fn split_unique_extension(base: &str) -> Option<(&str, &str)> {
    for compound in ["tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        if let Some(stem) = base
            .strip_suffix(compound)
            .and_then(|stem| stem.strip_suffix('.'))
            && !stem.is_empty()
        {
            return Some((stem, &base[stem.len() + 1..]));
        }
    }
    let (stem, ext) = base.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() {
        return None;
    }
    Some((stem, ext))
}

pub fn unique_name_ext(dir: &Path, base: &str) -> String {
    if !occupied(&dir.join(base)) {
        return base.to_string();
    }
    for n in 2..10_000 {
        let candidate = match split_unique_extension(base) {
            Some((stem, ext)) => format!("{stem} ({n}).{ext}"),
            None => format!("{base} ({n})"),
        };
        if !occupied(&dir.join(&candidate)) {
            return candidate;
        }
    }
    free_fallback(dir, |tag| match split_unique_extension(base) {
        Some((stem, ext)) => format!("{stem} ({tag}).{ext}"),
        None => format!("{base} ({tag})"),
    })
}

pub fn unique_file_name(dir: &Path, name: &str, is_dir: bool) -> String {
    let make = |tag: &str| -> String {
        if is_dir {
            format!("{name} ({tag})")
        } else {
            match split_unique_extension(name) {
                Some((stem, ext)) => format!("{stem} ({tag}).{ext}"),
                None => format!("{name} ({tag})"),
            }
        }
    };
    for n in 2..10_000 {
        let candidate = make(&n.to_string());
        if !occupied(&dir.join(&candidate)) {
            return candidate;
        }
    }
    free_fallback(dir, make)
}

pub fn copy_name(dir: &Path, name: &str, is_dir: bool) -> String {
    let make = |suffix: &str| {
        if is_dir {
            format!("{name} - Copia{suffix}")
        } else {
            match split_unique_extension(name) {
                Some((stem, ext)) => format!("{stem} - Copia{suffix}.{ext}"),
                None => format!("{name} - Copia{suffix}"),
            }
        }
    };
    let first = make("");
    if !occupied(&dir.join(&first)) {
        return first;
    }
    for n in 2..10_000 {
        let candidate = make(&format!(" ({n})"));
        if !occupied(&dir.join(&candidate)) {
            return candidate;
        }
    }
    free_fallback(dir, |tag| make(&format!(" ({tag})")))
}

pub fn new_folder(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name(dir, "Nueva carpeta");
    let path = dir.join(name);
    fs::create_dir(&path).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    Ok(path)
}

pub fn new_text_file(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name_ext(dir, "Nuevo documento de texto.txt");
    let path = dir.join(name);
    create_new_file(&path, b"").map_err(|e| format!("No se pudo crear el documento: {e}"))?;
    Ok(path)
}

pub fn new_csv_file(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name_ext(dir, "Nuevo documento CSV.csv");
    let path = dir.join(name);
    create_new_file(&path, b"").map_err(|e| format!("No se pudo crear la hoja de cálculo: {e}"))?;
    Ok(path)
}

pub fn new_markdown_file(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name_ext(dir, "Nuevo documento Markdown.md");
    let path = dir.join(name);
    create_new_file(&path, b"").map_err(|e| format!("No se pudo crear el documento: {e}"))?;
    Ok(path)
}

pub fn new_json_file(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name_ext(dir, "Nuevo documento JSON.json");
    let path = dir.join(name);
    create_new_file(&path, b"{}\n").map_err(|e| format!("No se pudo crear el documento: {e}"))?;
    Ok(path)
}

pub fn new_zip_file(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name_ext(dir, "Nueva carpeta comprimida.zip");
    let path = dir.join(name);
    let empty_zip: [u8; 22] = [
        0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    create_new_file(&path, &empty_zip)
        .map_err(|e| format!("No se pudo crear el archivo ZIP: {e}"))?;
    Ok(path)
}

pub fn new_shortcut(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name_ext(dir, "Nuevo acceso directo.desktop");
    let path = dir.join(name);
    let home = crate::places::home_dir();
    let content = format!(
        "[Desktop Entry]\nType=Link\nName=Nuevo acceso directo\nURL=file://{}\nIcon=folder\n",
        percent_encode(&home.to_string_lossy())
    );
    create_new_file(&path, content.as_bytes())
        .map_err(|e| format!("No se pudo crear el acceso directo: {e}"))?;
    Ok(path)
}

#[allow(dead_code)]
pub fn compress_zip(dir: &Path, sources: &[PathBuf]) -> Result<PathBuf, String> {
    archive::compress(
        dir,
        sources,
        ArchiveFormat::Zip,
        &archive::progress_handle(),
    )
}

#[allow(dead_code)]
pub fn compress_tar_gz(dir: &Path, sources: &[PathBuf]) -> Result<PathBuf, String> {
    archive::compress(
        dir,
        sources,
        ArchiveFormat::TarGz,
        &archive::progress_handle(),
    )
}

#[allow(dead_code)]
pub fn compress_tar(dir: &Path, sources: &[PathBuf]) -> Result<PathBuf, String> {
    archive::compress(
        dir,
        sources,
        ArchiveFormat::Tar,
        &archive::progress_handle(),
    )
}

#[allow(dead_code)]
pub fn compress_7z(dir: &Path, sources: &[PathBuf]) -> Result<PathBuf, String> {
    archive::compress(
        dir,
        sources,
        ArchiveFormat::SevenZ,
        &archive::progress_handle(),
    )
}

#[allow(dead_code)]
pub fn extract_zip(archive: &Path) -> Result<PathBuf, String> {
    archive::extract_all(archive, &archive::progress_handle())
}

pub fn empty_trash() -> Result<(), String> {
    empty_trash_dir(&crate::places::trash_dir())
}

pub fn empty_trash_dir(trash_files: &Path) -> Result<(), String> {
    let Some(trash_root) = trash_files.parent() else {
        return Err("Ruta de papelera no válida".into());
    };
    let mut errors = Vec::new();
    let mut failed = HashSet::new();
    if let Ok(reader) = fs::read_dir(trash_files) {
        for item in reader.flatten() {
            if let Err(error) = remove_path(&item.path()) {
                failed.insert(item.file_name());
                errors.push(error);
            }
        }
    }
    if let Ok(reader) = fs::read_dir(trash_root.join("info")) {
        for item in reader.flatten() {
            if item
                .path()
                .file_stem()
                .is_some_and(|stem| failed.contains(stem))
            {
                continue;
            }
            if let Err(error) = remove_path(&item.path()) {
                errors.push(error);
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    if new_name.trim().is_empty() {
        return Err("El nombre no puede estar vacío".into());
    }
    if new_name.contains('/')
        || new_name.chars().any(|c| c.is_control())
        || new_name == "."
        || new_name == ".."
    {
        return Err("Nombre no válido".into());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "La ruta no tiene carpeta padre".to_string())?;
    let target = parent.join(new_name);
    if target == path {
        return Ok(target);
    }
    if occupied(&target) {
        return Err(format!("Ya existe un elemento llamado «{new_name}»"));
    }
    fs::rename(path, &target).map_err(|e| format!("No se pudo renombrar: {e}"))?;
    Ok(target)
}

fn set_times(path: &Path, meta: &fs::Metadata) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    let to_timespec = |time: std::io::Result<std::time::SystemTime>| -> libc::timespec {
        let duration = time
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        match duration {
            Some(d) => libc::timespec {
                tv_sec: d.as_secs() as libc::time_t,
                tv_nsec: d.subsec_nanos() as libc::c_long,
            },
            None => libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
        }
    };
    let times = [to_timespec(meta.accessed()), to_timespec(meta.modified())];
    unsafe {
        libc::utimensat(libc::AT_FDCWD, c_path.as_ptr(), times.as_ptr(), 0);
    }
}

pub fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if meta.is_dir() {
        if let Ok(existing) = fs::symlink_metadata(dst)
            && !existing.is_dir()
        {
            return Err(format!("Ya existe un elemento en {}", dst.display()));
        }
        fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        let _ = fs::set_permissions(dst, meta.permissions());
        set_times(dst, &meta);
        Ok(())
    } else if meta.file_type().is_symlink() {
        if occupied(dst) {
            return Err(format!("Ya existe un elemento en {}", dst.display()));
        }
        let target = fs::read_link(src).map_err(|e| format!("{}: {e}", src.display()))?;
        std::os::unix::fs::symlink(&target, dst).map_err(|e| format!("{}: {e}", dst.display()))
    } else if meta.file_type().is_file() {
        if occupied(dst) {
            return Err(format!("Ya existe un elemento en {}", dst.display()));
        }
        fs::copy(src, dst).map_err(|e| format!("{}: {e}", src.display()))?;
        let _ = fs::set_permissions(dst, meta.permissions());
        set_times(dst, &meta);
        Ok(())
    } else {
        Err(format!("{}: tipo de archivo no compatible", src.display()))
    }
}

pub fn remove_path(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(|e| format!("{}: {e}", path.display()))
}

pub fn move_path(src: &Path, dst: &Path) -> Result<(), String> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(18) => {
            copy_recursive(src, dst)?;
            remove_path(src)
        }
        Err(e) => Err(format!("{}: {e}", src.display())),
    }
}

#[derive(Clone, Debug, Default)]
pub struct CopyReport {
    pub done: usize,
    pub skipped: usize,
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub errors: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictPolicy {
    Replace,
    Skip,
    KeepBoth,
}

pub fn copy_into_report(sources: &[PathBuf], dest_dir: &Path, cut: bool) -> CopyReport {
    copy_into_with_policy(sources, dest_dir, cut, ConflictPolicy::KeepBoth)
}

fn normalize_lexical(path: &Path) -> PathBuf {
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

fn canonical_or_lexical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalize_lexical(path))
}

fn same_entry(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
        (Ok(am), Ok(bm)) => am.dev() == bm.dev() && am.ino() == bm.ino(),
        _ => false,
    }
}

fn dest_inside_source(src: &Path, dest_dir: &Path) -> bool {
    let src_real = canonical_or_lexical(src);
    let dest_real = canonical_or_lexical(dest_dir);
    dest_real.starts_with(&src_real)
}

fn temporary_sibling(target: &Path, suffix: &str) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archivo".to_string());
    let pid = std::process::id();
    let mut extra = 0;
    loop {
        let tag = if extra == 0 {
            format!(".{name}.fm-{suffix}-{pid}")
        } else {
            format!(".{name}.fm-{suffix}-{pid}-{extra}")
        };
        let candidate = parent.join(tag);
        if !occupied(&candidate) {
            return candidate;
        }
        extra += 1;
    }
}

fn copy_replace(src: &Path, dst: &Path) -> Result<(), String> {
    let src_meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if src_meta.is_dir()
        && let Ok(dst_meta) = fs::symlink_metadata(dst)
        && dst_meta.is_dir()
    {
        fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_replace(&entry.path(), &dst.join(entry.file_name()))?;
        }
        let _ = fs::set_permissions(dst, src_meta.permissions());
        set_times(dst, &src_meta);
        return Ok(());
    }
    let tmp = temporary_sibling(dst, "tmp");
    if let Err(error) = copy_recursive(src, &tmp) {
        let _ = remove_path(&tmp);
        return Err(error);
    }
    if occupied(dst) {
        let backup = temporary_sibling(dst, "bak");
        if let Err(error) = fs::rename(dst, &backup) {
            let _ = remove_path(&tmp);
            return Err(format!("{}: {error}", dst.display()));
        }
        match fs::rename(&tmp, dst) {
            Ok(()) => {
                let _ = remove_path(&backup);
                Ok(())
            }
            Err(error) => {
                let _ = fs::rename(&backup, dst);
                let _ = remove_path(&tmp);
                Err(format!("{}: {error}", dst.display()))
            }
        }
    } else {
        match fs::rename(&tmp, dst) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = remove_path(&tmp);
                Err(format!("{}: {error}", dst.display()))
            }
        }
    }
}

fn move_replace(src: &Path, dst: &Path) -> Result<(), String> {
    let src_meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if src_meta.is_dir()
        && let Ok(dst_meta) = fs::symlink_metadata(dst)
        && dst_meta.is_dir()
    {
        fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            move_replace(&entry.path(), &dst.join(entry.file_name()))?;
        }
        fs::remove_dir(src).map_err(|e| format!("{}: {e}", src.display()))
    } else if occupied(dst) {
        let backup = temporary_sibling(dst, "bak");
        fs::rename(dst, &backup).map_err(|e| format!("{}: {e}", dst.display()))?;
        match move_path(src, dst) {
            Ok(()) => {
                let _ = remove_path(&backup);
                Ok(())
            }
            Err(error) => {
                let _ = fs::rename(&backup, dst);
                Err(error)
            }
        }
    } else {
        move_path(src, dst)
    }
}

pub fn copy_into_with_policy(
    sources: &[PathBuf],
    dest_dir: &Path,
    cut: bool,
    policy: ConflictPolicy,
) -> CopyReport {
    let mut report = CopyReport::default();
    let dest_dir = normalize_lexical(dest_dir);
    let dest_canon = canonical_or_lexical(&dest_dir);
    for src in sources {
        let Ok(meta) = fs::symlink_metadata(src) else {
            report
                .errors
                .push(format!("No se encontró: {}", src.display()));
            continue;
        };
        let src_norm = normalize_lexical(src);
        if meta.is_dir() && dest_inside_source(src, &dest_dir) {
            report
                .errors
                .push("No se puede copiar una carpeta dentro de sí misma".into());
            continue;
        }
        let name = src_norm
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archivo")
            .to_string();
        let is_dir = meta.is_dir();
        let mut target = dest_dir.join(&name);
        let same_path = target == src_norm || same_entry(src, &target);
        let same_parent = src_norm.parent() == Some(dest_dir.as_path())
            || src
                .parent()
                .is_some_and(|parent| canonical_or_lexical(parent) == dest_canon);
        if cut && (same_path || same_parent) {
            report.skipped += 1;
            continue;
        }
        let mut replace = false;
        if same_path {
            let new_name = copy_name(&dest_dir, &name, is_dir);
            target = dest_dir.join(new_name);
        } else if occupied(&target) {
            match policy {
                ConflictPolicy::Skip => {
                    report.skipped += 1;
                    continue;
                }
                ConflictPolicy::Replace => {
                    replace = true;
                }
                ConflictPolicy::KeepBoth => {
                    let new_name = if cut {
                        unique_file_name(&dest_dir, &name, is_dir)
                    } else {
                        copy_name(&dest_dir, &name, is_dir)
                    };
                    target = dest_dir.join(new_name);
                }
            }
        }
        let result = if cut {
            if replace {
                move_replace(src, &target)
            } else {
                move_path(src, &target)
            }
        } else if replace {
            copy_replace(src, &target)
        } else {
            copy_recursive(src, &target)
        };
        match result {
            Ok(()) => {
                report.done += 1;
                if cut {
                    report.moved.push((src.clone(), target));
                }
            }
            Err(error) => report.errors.push(error),
        }
    }
    report
}

#[allow(dead_code)]
pub fn copy_into(sources: &[PathBuf], dest_dir: &Path, cut: bool) -> Result<usize, String> {
    let report = copy_into_report(sources, dest_dir, cut);
    if report.errors.is_empty() {
        Ok(report.done)
    } else {
        Err(report.errors.join("; "))
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_trashinfo(content: &str) -> Option<(PathBuf, String)> {
    let mut path: Option<PathBuf> = None;
    let mut date = String::new();
    let mut in_info = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_info = line == "[Trash Info]";
            continue;
        }
        if !in_info {
            continue;
        }
        if let Some(value) = line.strip_prefix("Path=") {
            let decoded = PathBuf::from(percent_decode(value));
            path = Some(if decoded.is_absolute() {
                decoded
            } else {
                crate::places::home_dir().join(decoded)
            });
        } else if let Some(value) = line.strip_prefix("DeletionDate=") {
            date = value.to_string();
        }
    }
    path.map(|path| (path, date))
}

fn trash_info_path(trashed_path: &Path) -> Option<PathBuf> {
    let files_dir = trashed_path.parent()?;
    if files_dir.file_name()? != "files" {
        return None;
    }
    let info_dir = files_dir.parent()?.join("info");
    let name = trashed_path.file_name()?.to_str()?;
    Some(info_dir.join(format!("{name}.trashinfo")))
}

fn find_trashed_in(trash_files: &Path, original: &Path) -> Option<PathBuf> {
    let info_dir = trash_files.parent()?.join("info");
    let reader = fs::read_dir(&info_dir).ok()?;
    let mut best: Option<(String, PathBuf)> = None;
    for item in reader.flatten() {
        let path = item.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("trashinfo") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let Some((stored_path, date)) = parse_trashinfo(&content) else {
            continue;
        };
        if stored_path != original {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let candidate = trash_files.join(stem);
        if best
            .as_ref()
            .is_none_or(|(best_date, _)| date.as_str() >= best_date.as_str())
        {
            best = Some((date, candidate));
        }
    }
    best.map(|(_, path)| path)
}

fn trash_date_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&now, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

pub fn manual_trash_in(trash_files: &Path, path: &Path) -> Result<PathBuf, String> {
    let trash_root = trash_files
        .parent()
        .ok_or_else(|| "Ruta de papelera no válida".to_string())?;
    let info_dir = trash_root.join("info");
    fs::create_dir_all(trash_files).map_err(|e| format!("No se pudo crear la papelera: {e}"))?;
    fs::create_dir_all(&info_dir).map_err(|e| format!("No se pudo crear la papelera: {e}"))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archivo")
        .to_string();
    let trashed_name = unique_name(trash_files, &name);
    let trashed = trash_files.join(&trashed_name);
    let original = if path.is_absolute() {
        path.to_path_buf()
    } else {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    };
    move_path(path, &trashed)?;
    let content = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        percent_encode(&original.to_string_lossy()),
        trash_date_now()
    );
    if let Err(error) = fs::write(info_dir.join(format!("{trashed_name}.trashinfo")), content) {
        let _ = move_path(&trashed, path);
        return Err(format!("No se pudo mover a la papelera: {error}"));
    }
    Ok(trashed)
}

pub fn trash(paths: &[PathBuf]) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    if paths.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let trash_files = crate::places::trash_dir();
    match Command::new("gio")
        .arg("trash")
        .arg("-f")
        .arg("--")
        .args(paths)
        .output()
    {
        Ok(output) => {
            let mut pairs = Vec::new();
            for path in paths {
                if let Some(trashed) = find_trashed_in(&trash_files, path) {
                    pairs.push((path.clone(), trashed));
                }
            }
            let errors = if output.status.success() {
                Vec::new()
            } else {
                let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if detail.is_empty() {
                    vec!["No se pudo mover a la papelera".to_string()]
                } else {
                    vec![format!("No se pudo mover a la papelera: {detail}")]
                }
            };
            (pairs, errors)
        }
        Err(_) => {
            let mut pairs = Vec::new();
            let mut errors = Vec::new();
            for path in paths {
                match manual_trash_in(&trash_files, path) {
                    Ok(trashed) => pairs.push((path.clone(), trashed)),
                    Err(error) => errors.push(error),
                }
            }
            (pairs, errors)
        }
    }
}

#[allow(dead_code)]
pub fn trash_original_path(trashed_path: &Path) -> Option<PathBuf> {
    trash_info(trashed_path).map(|(path, _)| path)
}

pub fn trash_info(trashed_path: &Path) -> Option<(PathBuf, String)> {
    let info = trash_info_path(trashed_path)?;
    let content = fs::read_to_string(info).ok()?;
    parse_trashinfo(&content)
}

pub fn restore_from_trash(trashed_path: &Path) -> Result<PathBuf, String> {
    if fs::symlink_metadata(trashed_path).is_err() {
        return Err(format!(
            "No se encontró en la papelera: {}",
            trashed_path.display()
        ));
    }
    let info_path = trash_info_path(trashed_path)
        .ok_or_else(|| "No se encontró la información de la papelera".to_string())?;
    let content = fs::read_to_string(&info_path)
        .map_err(|e| format!("No se encontró la información de la papelera: {e}"))?;
    let (original, _) = parse_trashinfo(&content)
        .ok_or_else(|| "Información de la papelera no válida".to_string())?;
    if fs::symlink_metadata(&original).is_ok() {
        return Err(format!("Ya existe un elemento en {}", original.display()));
    }
    if let Some(parent) = original.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("No se pudo crear la carpeta de destino: {e}"))?;
    }
    move_path(trashed_path, &original)?;
    let _ = fs::remove_file(&info_path);
    Ok(original)
}

pub fn remove_from_trash(path: &Path) -> Result<(), String> {
    remove_path(path)?;
    if let Some(info) = trash_info_path(path) {
        let _ = fs::remove_file(info);
    }
    Ok(())
}

pub fn restore_trash_pairs(
    pairs: &[(PathBuf, PathBuf)],
) -> (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let mut restored = Vec::new();
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    for (original, trashed) in pairs {
        match restore_from_trash(trashed) {
            Ok(path) => restored.push(path),
            Err(error) => {
                failed.push((original.clone(), trashed.clone()));
                errors.push(error);
            }
        }
    }
    (restored, failed, errors)
}

pub fn undo_rename(from: &Path, to: &Path) -> Result<(), String> {
    if fs::symlink_metadata(from).is_ok() {
        return Err(format!("Ya existe un elemento en {}", from.display()));
    }
    if fs::symlink_metadata(to).is_err() {
        return Err(format!("El elemento ya no existe: {}", to.display()));
    }
    move_path(to, from)
}

pub fn undo_move(
    pairs: &[(PathBuf, PathBuf)],
) -> (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let mut restored = Vec::new();
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    for (original, current) in pairs.iter().rev() {
        if fs::symlink_metadata(original).is_ok() {
            failed.push((original.clone(), current.clone()));
            errors.push(format!("Ya existe un elemento en {}", original.display()));
            continue;
        }
        if fs::symlink_metadata(current).is_err() {
            failed.push((original.clone(), current.clone()));
            errors.push(format!("El elemento ya no existe: {}", current.display()));
            continue;
        }
        match move_path(current, original) {
            Ok(()) => restored.push(original.clone()),
            Err(error) => {
                failed.push((original.clone(), current.clone()));
                errors.push(error);
            }
        }
    }
    restored.reverse();
    failed.reverse();
    (restored, failed, errors)
}

pub fn undo_created(path: &Path, is_dir: bool, content: &[u8]) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("El elemento ya no existe: {e}"))?;
    if is_dir {
        if !meta.is_dir() {
            return Err("El tipo del elemento cambió".into());
        }
        let mut reader = fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if reader.next().is_some() {
            return Err("La carpeta no está vacía".into());
        }
        fs::remove_dir(path).map_err(|e| format!("{}: {e}", path.display()))
    } else {
        if !meta.is_file() {
            return Err("El tipo del elemento cambió".into());
        }
        let current = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if current != content {
            return Err("El archivo fue modificado; no se eliminó".into());
        }
        fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

pub fn redo_rename(from: &Path, to: &Path) -> Result<(), String> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(format!("Ya existe un elemento en {}", to.display()));
    }
    if fs::symlink_metadata(from).is_err() {
        return Err(format!("El elemento ya no existe: {}", from.display()));
    }
    move_path(from, to)
}

pub fn redo_move(
    pairs: &[(PathBuf, PathBuf)],
) -> (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let mut moved = Vec::new();
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    for (original, current) in pairs {
        if fs::symlink_metadata(current).is_ok() {
            failed.push((original.clone(), current.clone()));
            errors.push(format!("Ya existe un elemento en {}", current.display()));
            continue;
        }
        if fs::symlink_metadata(original).is_err() {
            failed.push((original.clone(), current.clone()));
            errors.push(format!("El elemento ya no existe: {}", original.display()));
            continue;
        }
        match move_path(original, current) {
            Ok(()) => moved.push(current.clone()),
            Err(error) => {
                failed.push((original.clone(), current.clone()));
                errors.push(error);
            }
        }
    }
    (moved, failed, errors)
}

pub fn redo_created(path: &Path, is_dir: bool, content: &[u8]) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(format!("Ya existe un elemento en {}", path.display()));
    }
    if is_dir {
        fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[allow(dead_code)]
pub fn open_with_default(path: &Path) -> Result<(), String> {
    crate::openwith::launch_default(path)
}

fn reap_child(mut child: std::process::Child) {
    let _ = std::thread::Builder::new()
        .name("reap-child".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

pub fn run_program(path: &Path) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    match Command::new(path).current_dir(parent).spawn() {
        Ok(child) => {
            reap_child(child);
            Ok(())
        }
        Err(error) => {
            if error.raw_os_error() == Some(libc::ENOEXEC) {
                Err(format!(
                    "No se pudo ejecutar «{}»: el archivo no tiene un formato ejecutable válido",
                    path.display()
                ))
            } else {
                Err(format!("No se pudo ejecutar «{}»: {error}", path.display()))
            }
        }
    }
}

pub fn run_shell_command(command: &str, dir: &Path) -> Result<(), String> {
    match Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .spawn()
    {
        Ok(child) => {
            reap_child(child);
            Ok(())
        }
        Err(error) => Err(format!("No se pudo ejecutar la acción: {error}")),
    }
}

pub fn open_terminal(dir: &Path) -> Result<(), String> {
    let candidates: [(&str, Option<&str>); 4] = [
        ("x-terminal-emulator", None),
        ("xfce4-terminal", Some("--working-directory")),
        ("gnome-terminal", Some("--working-directory")),
        ("konsole", Some("--workdir")),
    ];
    for (program, flag) in candidates {
        let mut command = Command::new(program);
        command.current_dir(dir);
        if let Some(flag) = flag {
            command.arg(flag).arg(dir);
        }
        if let Ok(child) = command.spawn() {
            reap_child(child);
            return Ok(());
        }
    }
    match Command::new("xterm").current_dir(dir).spawn() {
        Ok(child) => {
            reap_child(child);
            Ok(())
        }
        Err(error) => Err(format!("No se pudo abrir la terminal: {error}")),
    }
}

pub fn resolve_path_input(text: &str, home: &Path) -> PathBuf {
    let trimmed = text.trim().trim_matches('"').trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        return PathBuf::from(percent_decode(rest));
    }
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.join(rest);
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        path
    } else {
        home.join(path)
    }
}

pub fn rename_selection_range(name: &str, is_dir: bool) -> (usize, usize) {
    if is_dir || name.is_empty() {
        return (0, name.len());
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => (0, dot),
        _ => (0, name.len()),
    }
}

pub fn split_name_extension(name: &str) -> Option<(&str, &str)> {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => Some((stem, ext)),
        _ => None,
    }
}

pub fn rename_display_text(
    name: &str,
    is_dir: bool,
    show_extensions: bool,
) -> (String, Option<String>) {
    if !is_dir
        && !show_extensions
        && let Some((stem, ext)) = split_name_extension(name)
    {
        return (stem.to_string(), Some(format!(".{ext}")));
    }
    (name.to_string(), None)
}

pub fn rename_final_name(edited: &str, original_name: &str, hidden_ext: Option<&str>) -> String {
    let edited = edited.trim();
    if edited.is_empty() {
        return String::new();
    }
    let Some(ext) = hidden_ext else {
        return edited.to_string();
    };
    let Some(stem) = original_name.strip_suffix(ext) else {
        return edited.to_string();
    };
    if edited == stem {
        return original_name.to_string();
    }
    if edited.contains('.') {
        return edited.to_string();
    }
    format!("{edited}{ext}")
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2]))
        {
            out.push((high << 4) | low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let scheme = uri.get(..7)?;
    if !scheme.eq_ignore_ascii_case("file://") {
        return None;
    }
    let rest = &uri[7..];
    let local_path;
    let path_part = if rest.starts_with('/') {
        rest
    } else {
        let (host, tail) = rest.split_once('/')?;
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        local_path = format!("/{tail}");
        &local_path
    };
    let bytes = percent_decode_bytes(path_part);
    if bytes.is_empty() {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

pub fn path_to_file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte == b'/' || byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
        {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Parses clipboard text made of plain paths or file:// URIs, including the
/// GNOME `x-special/gnome-copied-files` text form ("copy"/"cut" + URIs).
/// Returns existing, deduplicated paths and whether the operation is a cut.
pub fn parse_clipboard_paths(text: &str) -> (Vec<PathBuf>, bool) {
    let mut cut = false;
    let mut first_line = true;
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if first_line {
            first_line = false;
            if line.eq_ignore_ascii_case("cut") {
                cut = true;
                continue;
            }
            if line.eq_ignore_ascii_case("copy") {
                continue;
            }
        }
        let is_uri = line
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"));
        let path = if is_uri {
            file_uri_to_path(line)
        } else {
            Some(PathBuf::from(line))
        };
        let Some(path) = path else {
            continue;
        };
        if path.as_os_str().is_empty() || std::fs::symlink_metadata(&path).is_err() {
            continue;
        }
        if seen.insert(path.clone()) {
            paths.push(path);
        }
    }
    (paths, cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-ops-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn runs_executable_program_in_its_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("run");
        let script = dir.join("run.sh");
        fs::write(&script, b"#!/bin/sh\nprintf ok > marker.txt\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        run_program(&script).unwrap();
        let marker = dir.join("marker.txt");
        let mut waited = 0;
        while !marker.exists() && waited < 300 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            waited += 1;
        }
        assert!(marker.exists());

        let plain = dir.join("plain.txt");
        fs::write(&plain, b"hola").unwrap();
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(run_program(&plain).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unique_names_increment() {
        let dir = temp_dir("unique");
        assert_eq!(unique_name(&dir, "Nueva carpeta"), "Nueva carpeta");
        fs::create_dir(dir.join("Nueva carpeta")).unwrap();
        assert_eq!(unique_name(&dir, "Nueva carpeta"), "Nueva carpeta (2)");
        fs::create_dir(dir.join("Nueva carpeta (2)")).unwrap();
        assert_eq!(unique_name(&dir, "Nueva carpeta"), "Nueva carpeta (3)");
        assert_eq!(unique_file_name(&dir, "foto.png", false), "foto (2).png");
        assert_eq!(unique_file_name(&dir, "carpeta", true), "carpeta (2)");
        assert_eq!(unique_name_ext(&dir, "nota.txt"), "nota.txt");
        fs::write(dir.join("nota.txt"), b"x").unwrap();
        assert_eq!(unique_name_ext(&dir, "nota.txt"), "nota (2).txt");
        fs::write(dir.join("nota (2).txt"), b"x").unwrap();
        assert_eq!(unique_name_ext(&dir, "nota.txt"), "nota (3).txt");
        fs::write(dir.join("respaldo.tar.gz"), b"x").unwrap();
        assert_eq!(
            unique_name_ext(&dir, "respaldo.tar.gz"),
            "respaldo (2).tar.gz"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_names_keep_extension() {
        let dir = temp_dir("copyname");
        assert_eq!(copy_name(&dir, "foto.png", false), "foto - Copia.png");
        fs::write(dir.join("foto - Copia.png"), b"x").unwrap();
        assert_eq!(copy_name(&dir, "foto.png", false), "foto - Copia (2).png");
        assert_eq!(
            copy_name(&dir, "carpeta.vieja", true),
            "carpeta.vieja - Copia"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_folder_and_rename() {
        let dir = temp_dir("rename");
        let folder = new_folder(&dir).unwrap();
        assert_eq!(folder.file_name().unwrap(), "Nueva carpeta");
        let renamed = rename(&folder, "Proyecto").unwrap();
        assert!(renamed.is_dir());
        assert!(!folder.exists());
        assert!(rename(&renamed, "Proyecto").is_ok());
        fs::write(dir.join("otro"), b"x").unwrap();
        assert!(rename(&renamed, "otro").is_err());
        assert!(rename(&renamed, "a/b").is_err());
        assert!(rename(&renamed, "   ").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_move_and_remove() {
        let dir = temp_dir("copy");
        let src = dir.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"hola").unwrap();
        fs::write(src.join("sub/b.txt"), b"mundo").unwrap();
        let dst = dir.join("dst");
        copy_recursive(&src, &dst).unwrap();
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"hola");
        assert_eq!(fs::read(dst.join("sub/b.txt")).unwrap(), b"mundo");
        let moved = dir.join("moved");
        move_path(&dst, &moved).unwrap();
        assert!(!dst.exists());
        assert!(moved.join("a.txt").exists());
        remove_path(&moved).unwrap();
        assert!(!moved.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_text_file_and_zip_roundtrip() {
        let dir = temp_dir("zip");
        let file = new_text_file(&dir).unwrap();
        assert_eq!(file.file_name().unwrap(), "Nuevo documento de texto.txt");
        assert!(file.exists());
        let csv = new_csv_file(&dir).unwrap();
        assert_eq!(csv.file_name().unwrap(), "Nuevo documento CSV.csv");
        assert!(csv.exists());
        if Command::new("zip").arg("-v").output().is_err()
            || Command::new("unzip").arg("-v").output().is_err()
        {
            if std::env::var_os("CI").is_some() {
                panic!("zip/unzip requeridos no instalados en CI");
            }
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::write(&file, b"hola").unwrap();
        let archive = compress_zip(&dir, std::slice::from_ref(&file)).unwrap();
        assert!(archive.exists());
        let extracted = extract_zip(&archive).unwrap();
        assert!(extracted.join("Nuevo documento de texto.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_into_avoids_overwrite_and_self_copy() {
        let dir = temp_dir("into");
        let a = dir.join("a.txt");
        fs::write(&a, b"uno").unwrap();
        let dest = dir.join("dest");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("a.txt"), b"dos").unwrap();
        copy_into(std::slice::from_ref(&a), &dest, false).unwrap();
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"dos");
        assert_eq!(fs::read(dest.join("a - Copia.txt")).unwrap(), b"uno");
        let folder = dir.join("folder");
        fs::create_dir_all(&folder).unwrap();
        assert!(copy_into(std::slice::from_ref(&folder), &folder, false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cut_paste_same_folder_is_noop_and_conflicts_get_numbered() {
        let dir = temp_dir("cut");
        let a = dir.join("a.txt");
        fs::write(&a, b"uno").unwrap();
        let report = copy_into_report(std::slice::from_ref(&a), &dir, true);
        assert_eq!(report.done, 0);
        assert_eq!(report.skipped, 1);
        assert!(report.errors.is_empty());
        assert!(a.exists());

        let dest = dir.join("dest");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("a.txt"), b"dos").unwrap();
        let report = copy_into_report(std::slice::from_ref(&a), &dest, true);
        assert_eq!(report.done, 1);
        assert!(report.errors.is_empty());
        assert!(!a.exists());
        assert_eq!(fs::read(dest.join("a (2).txt")).unwrap(), b"uno");
        assert_eq!(report.moved.len(), 1);

        let missing = dir.join("no-existe.txt");
        let report = copy_into_report(std::slice::from_ref(&missing), &dest, false);
        assert_eq!(report.done, 0);
        assert_eq!(report.errors.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trashinfo_roundtrip_and_restore() {
        let dir = temp_dir("trash");
        let home = dir.join("home");
        fs::create_dir_all(&home).unwrap();
        let trash_files = dir.join("Trash/files");
        let original = home.join("a b ñ.txt");
        fs::write(&original, b"hola").unwrap();
        let trashed = manual_trash_in(&trash_files, &original).unwrap();
        assert!(trashed.exists());
        assert!(!original.exists());
        assert_eq!(trash_original_path(&trashed), Some(original.clone()));
        let info = dir.join("Trash/info/a b ñ.txt.trashinfo");
        assert!(info.exists());
        let content = fs::read_to_string(&info).unwrap();
        assert!(content.contains("Path="));
        assert!(content.contains("%20"));
        assert!(content.contains("%C3%B1"));

        let restored = restore_from_trash(&trashed).unwrap();
        assert_eq!(restored, original);
        assert!(original.exists());
        assert!(!info.exists());

        let trashed_again = manual_trash_in(&trash_files, &original).unwrap();
        fs::write(&original, b"nuevo").unwrap();
        assert!(restore_from_trash(&trashed_again).is_err());
        assert!(trashed_again.exists());
        remove_from_trash(&trashed_again).unwrap();
        assert!(!trashed_again.exists());
        assert!(!dir.join("Trash/info/a b ñ.txt.trashinfo").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_trash_dir_clears_files_and_info() {
        let dir = temp_dir("empty");
        let trash_files = dir.join("Trash/files");
        fs::create_dir_all(trash_files.join("sub")).unwrap();
        fs::create_dir_all(dir.join("Trash/info")).unwrap();
        fs::write(trash_files.join("a.txt"), b"x").unwrap();
        fs::write(trash_files.join("sub/b.txt"), b"y").unwrap();
        fs::write(dir.join("Trash/info/a.txt.trashinfo"), b"z").unwrap();
        empty_trash_dir(&trash_files).unwrap();
        assert_eq!(fs::read_dir(&trash_files).unwrap().count(), 0);
        assert_eq!(fs::read_dir(dir.join("Trash/info")).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_rename_move_and_created() {
        let dir = temp_dir("undo");
        let a = dir.join("a.txt");
        fs::write(&a, b"uno").unwrap();
        let b = rename(&a, "b.txt").unwrap();
        undo_rename(&a, &b).unwrap();
        assert!(a.exists());
        assert!(!b.exists());

        let dest = dir.join("dest");
        fs::create_dir_all(&dest).unwrap();
        let report = copy_into_report(std::slice::from_ref(&a), &dest, true);
        assert_eq!(report.done, 1);
        let (restored, failed, errors) = undo_move(&report.moved);
        assert!(errors.is_empty());
        assert!(failed.is_empty());
        assert_eq!(restored, vec![a.clone()]);
        assert!(a.exists());
        assert!(!dest.join("a.txt").exists());

        let created = new_folder(&dir).unwrap();
        undo_created(&created, true, b"").unwrap();
        assert!(!created.exists());
        let non_empty = new_folder(&dir).unwrap();
        fs::write(non_empty.join("x"), b"x").unwrap();
        assert!(undo_created(&non_empty, true, b"").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_types_conflict_policies_and_redo() {
        let dir = temp_dir("types");
        let md = new_markdown_file(&dir).unwrap();
        assert_eq!(md.file_name().unwrap(), "Nuevo documento Markdown.md");
        let json = new_json_file(&dir).unwrap();
        assert_eq!(fs::read_to_string(&json).unwrap(), "{}\n");
        let zip = new_zip_file(&dir).unwrap();
        assert_eq!(fs::read(&zip).unwrap().len(), 22);
        let shortcut = new_shortcut(&dir).unwrap();
        assert!(
            fs::read_to_string(&shortcut)
                .unwrap()
                .contains("[Desktop Entry]")
        );

        let src = dir.join("a.txt");
        fs::write(&src, b"uno").unwrap();
        let dest = dir.join("dest");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("a.txt"), b"viejo").unwrap();
        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &dest,
            false,
            ConflictPolicy::Skip,
        );
        assert_eq!(report.skipped, 1);
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"viejo");
        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &dest,
            false,
            ConflictPolicy::Replace,
        );
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"uno");
        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &dest,
            false,
            ConflictPolicy::KeepBoth,
        );
        assert_eq!(report.done, 1);
        assert!(dest.join("a - Copia.txt").exists());

        let renamed = rename(&src, "b.txt").unwrap();
        undo_rename(&src, &renamed).unwrap();
        assert!(src.exists());
        redo_rename(&src, &renamed).unwrap();
        assert!(renamed.exists());
        assert!(!src.exists());

        let mover = dir.join("mover.txt");
        fs::write(&mover, b"x").unwrap();
        let dest2 = dir.join("dest2");
        fs::create_dir_all(&dest2).unwrap();
        let report = copy_into_report(std::slice::from_ref(&mover), &dest2, true);
        assert_eq!(report.done, 1);
        let (restored, failed, errors) = undo_move(&report.moved);
        assert!(errors.is_empty());
        assert!(failed.is_empty());
        assert_eq!(restored, vec![mover.clone()]);
        let (moved, failed, errors) = redo_move(&report.moved);
        assert!(errors.is_empty());
        assert!(failed.is_empty());
        assert_eq!(moved, vec![dest2.join("mover.txt")]);
        assert!(!mover.exists());
        let created = dir.join("nueva");
        redo_created(&created, true, b"").unwrap();
        assert!(created.is_dir());
        let file = dir.join("nuevo.txt");
        redo_created(&file, false, b"hola").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"hola");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_path_copy_never_removes_source() {
        let dir = temp_dir("samepath");
        let src = dir.join("archivo.txt");
        fs::write(&src, b"datos importantes").unwrap();

        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &dir,
            false,
            ConflictPolicy::Replace,
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(&src).unwrap(), b"datos importantes");
        assert_eq!(
            fs::read(dir.join("archivo - Copia.txt")).unwrap(),
            b"datos importantes"
        );

        let dotted = dir.join(".").join("archivo.txt");
        let report = copy_into_with_policy(
            std::slice::from_ref(&dotted),
            &dir,
            false,
            ConflictPolicy::KeepBoth,
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(&src).unwrap(), b"datos importantes");
        assert_eq!(
            fs::read(dir.join("archivo - Copia (2).txt")).unwrap(),
            b"datos importantes"
        );

        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &dir,
            false,
            ConflictPolicy::Skip,
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(&src).unwrap(), b"datos importantes");
        assert_eq!(
            fs::read(dir.join("archivo - Copia (3).txt")).unwrap(),
            b"datos importantes"
        );

        let report = copy_into_report(std::slice::from_ref(&src), &dir, false);
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(&src).unwrap(), b"datos importantes");
        assert_eq!(
            fs::read(dir.join("archivo - Copia (4).txt")).unwrap(),
            b"datos importantes"
        );

        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &dir,
            true,
            ConflictPolicy::Replace,
        );
        assert_eq!(report.skipped, 1);
        assert_eq!(report.done, 0);
        assert!(src.exists());

        let folder = dir.join("carpeta");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("dentro.txt"), b"x").unwrap();
        let report = copy_into_with_policy(
            std::slice::from_ref(&folder),
            &dir,
            false,
            ConflictPolicy::Replace,
        );
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(folder.join("dentro.txt")).unwrap(), b"x");
        assert_eq!(
            fs::read(dir.join("carpeta - Copia").join("dentro.txt")).unwrap(),
            b"x"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_path_input_and_rename_selection() {
        let home = Path::new("/home/spin");
        assert_eq!(
            resolve_path_input("~/Descargas", home),
            home.join("Descargas")
        );
        assert_eq!(resolve_path_input("~", home), home.to_path_buf());
        assert_eq!(
            resolve_path_input("  \"/tmp/a b\"  ", home),
            PathBuf::from("/tmp/a b")
        );
        assert_eq!(resolve_path_input("/var", home), PathBuf::from("/var"));
        assert_eq!(resolve_path_input(".local", home), home.join(".local"));
        assert_eq!(
            resolve_path_input("Documentos/Thunar", home),
            home.join("Documentos/Thunar")
        );
        assert_eq!(
            resolve_path_input("file:///tmp/a%20b", home),
            PathBuf::from("/tmp/a b")
        );

        assert_eq!(rename_selection_range("foto.png", false), (0, 4));
        assert_eq!(rename_selection_range("sin_extension", false), (0, 13));
        assert_eq!(rename_selection_range(".bashrc", false), (0, 7));
        assert_eq!(rename_selection_range("carpeta.vieja", true), (0, 13));
    }

    #[test]
    fn rename_with_hidden_extension_keeps_or_replaces_extension() {
        assert_eq!(
            rename_display_text("documento.txt", false, false),
            ("documento".to_string(), Some(".txt".to_string()))
        );
        assert_eq!(
            rename_display_text("documento.txt", false, true),
            ("documento.txt".to_string(), None)
        );
        assert_eq!(
            rename_display_text("carpeta.vieja", true, false),
            ("carpeta.vieja".to_string(), None)
        );
        assert_eq!(
            rename_display_text(".bashrc", false, false),
            (".bashrc".to_string(), None)
        );
        assert_eq!(
            rename_display_text("sin_extension", false, false),
            ("sin_extension".to_string(), None)
        );

        let hidden = Some(".txt");
        assert_eq!(
            rename_final_name("prueba", "documento.txt", hidden),
            "prueba.txt"
        );
        assert_eq!(
            rename_final_name("prueba.txt", "documento.txt", hidden),
            "prueba.txt"
        );
        assert_eq!(
            rename_final_name("prueba.md", "documento.txt", hidden),
            "prueba.md"
        );
        assert_eq!(
            rename_final_name("documento", "documento.txt", hidden),
            "documento.txt"
        );
        assert_eq!(
            rename_final_name("documento.v2", "documento.v2.txt", hidden),
            "documento.v2.txt"
        );
        assert_eq!(rename_final_name("  ", "documento.txt", hidden), "");
        assert_eq!(
            rename_final_name("prueba.txt", "documento.txt", None),
            "prueba.txt"
        );
        assert_eq!(
            rename_final_name("prueba.txt.txt", "documento.txt", None),
            "prueba.txt.txt"
        );
    }

    #[test]
    fn file_uris_and_clipboard_text_parse_paths() {
        assert_eq!(percent_decode_bytes("a%20b%2Fc"), b"a b/c");
        assert_eq!(percent_decode_bytes("100%ZZ%2"), b"100%ZZ%2");
        assert_eq!(
            file_uri_to_path("file:///tmp/a%20b.txt"),
            Some(PathBuf::from("/tmp/a b.txt"))
        );
        assert_eq!(
            file_uri_to_path("file://localhost/tmp/x.txt"),
            Some(PathBuf::from("/tmp/x.txt"))
        );
        assert_eq!(file_uri_to_path("file://remote/tmp/x.txt"), None);
        assert_eq!(file_uri_to_path("http://example.com/x"), None);
        assert_eq!(file_uri_to_path("file://"), None);
        assert_eq!(
            path_to_file_uri(Path::new("/tmp/a b/ñ.txt")),
            "file:///tmp/a%20b/%C3%B1.txt"
        );
        assert_eq!(
            file_uri_to_path(&path_to_file_uri(Path::new("/tmp/a b/ñ.txt"))),
            Some(PathBuf::from("/tmp/a b/ñ.txt"))
        );

        let dir = temp_dir("clip");
        let con_espacio = dir.join("con espacio.txt");
        let b = dir.join("b.txt");
        fs::write(&con_espacio, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let uri_a = format!("file://{}/con%20espacio.txt", dir.display());
        let uri_b = format!("file://localhost{}", b.display());
        let plain_a = con_espacio.display().to_string();
        let plain_b = b.display().to_string();

        let (paths, cut) = parse_clipboard_paths(&format!("{plain_a}\n{plain_b}\n{plain_a}"));
        assert!(!cut);
        assert_eq!(paths, vec![con_espacio.clone(), b.clone()]);

        let (paths, cut) = parse_clipboard_paths(&format!("{uri_a}\n{uri_b}\n{plain_a}"));
        assert!(!cut);
        assert_eq!(paths, vec![con_espacio.clone(), b.clone()]);

        let (paths, cut) = parse_clipboard_paths(&format!("cut\n{uri_b}\nmissing.txt"));
        assert!(cut);
        assert_eq!(paths, vec![b.clone()]);

        let (paths, cut) = parse_clipboard_paths(&format!("copy\n{uri_a}"));
        assert!(!cut);
        assert_eq!(paths, vec![con_espacio.clone()]);

        let (paths, cut) = parse_clipboard_paths("not a path\nfile:///no/existe\nhttp://x");
        assert!(!cut);
        assert!(paths.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn undo_created_preserves_modified_file() {
        let dir = temp_dir("undo-created");
        let file = new_text_file(&dir).unwrap();
        fs::write(&file, b"trabajo importante").unwrap();
        assert!(undo_created(&file, false, b"").is_err());
        assert!(file.exists());
        let empty = new_text_file(&dir).unwrap();
        undo_created(&empty, false, b"").unwrap();
        assert!(!empty.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symlink_alias_replace_and_self_copy_are_safe() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("alias");
        let real = dir.join("real");
        fs::create_dir_all(real.join("sub")).unwrap();
        fs::write(real.join("sub/f.txt"), b"original").unwrap();
        let link = dir.join("link");
        symlink(&real, &link).unwrap();

        let src = real.join("sub");
        let report = copy_into_with_policy(
            std::slice::from_ref(&src),
            &link,
            false,
            ConflictPolicy::Replace,
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.done, 1);
        assert_eq!(fs::read(src.join("f.txt")).unwrap(), b"original");

        let self_dir = dir.join("a");
        fs::create_dir_all(&self_dir).unwrap();
        fs::write(self_dir.join("f"), b"x").unwrap();
        let self_link = dir.join("self-link");
        symlink(&self_dir, &self_link).unwrap();
        let report = copy_into_with_policy(
            std::slice::from_ref(&self_dir),
            &self_link,
            false,
            ConflictPolicy::KeepBoth,
        );
        assert!(!report.errors.is_empty());
        assert!(!self_dir.join("a").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dangling_symlinks_are_never_followed_when_copying_or_creating() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("dangling");
        let src = dir.join("src");
        let dest = dir.join("dest");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("a.txt"), b"nuevo").unwrap();
        let outside = dir.join("fuera.txt");
        symlink(&outside, dest.join("a.txt")).unwrap();
        let report =
            copy_into_with_policy(&[src.join("a.txt")], &dest, false, ConflictPolicy::KeepBoth);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(!outside.exists());
        assert_eq!(fs::read(dest.join("a - Copia.txt")).unwrap(), b"nuevo");

        let create_dest = dir.join("create");
        fs::create_dir_all(&create_dest).unwrap();
        let victim = dir.join("victima.txt");
        symlink(&victim, create_dest.join("Nuevo documento de texto.txt")).unwrap();
        let created = new_text_file(&create_dest).unwrap();
        assert_eq!(
            created.file_name().unwrap(),
            "Nuevo documento de texto (2).txt"
        );
        assert!(!victim.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_replace_merges_without_deleting_destination_contents() {
        let dir = temp_dir("merge");
        let src_parent = dir.join("src-parent");
        let dest_parent = dir.join("dest-parent");
        fs::create_dir_all(src_parent.join("docs")).unwrap();
        fs::create_dir_all(dest_parent.join("docs")).unwrap();
        fs::write(src_parent.join("docs/nuevo.txt"), b"nuevo").unwrap();
        fs::write(dest_parent.join("docs/viejo.txt"), b"viejo").unwrap();
        fs::write(dest_parent.join("docs/nuevo.txt"), b"antiguo").unwrap();
        let report = copy_into_with_policy(
            &[src_parent.join("docs")],
            &dest_parent,
            false,
            ConflictPolicy::Replace,
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(
            fs::read(dest_parent.join("docs/nuevo.txt")).unwrap(),
            b"nuevo"
        );
        assert_eq!(
            fs::read(dest_parent.join("docs/viejo.txt")).unwrap(),
            b"viejo"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn relative_trashinfo_path_resolves_against_home() {
        let (path, date) = parse_trashinfo(
            "[Trash Info]\nPath=Documentos/prueba.txt\nDeletionDate=2026-12-29T10:00:00\n",
        )
        .unwrap();
        assert_eq!(
            path,
            crate::places::home_dir().join("Documentos/prueba.txt")
        );
        assert_eq!(date, "2026-12-29T10:00:00");
    }
}
