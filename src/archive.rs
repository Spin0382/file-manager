use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarXz,
    TarBz2,
}

impl ArchiveFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if name.ends_with(".zip") {
            Some(Self::Zip)
        } else if name.ends_with(".7z") {
            Some(Self::SevenZ)
        } else if name.ends_with(".rar") {
            Some(Self::Rar)
        } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            Some(Self::TarXz)
        } else if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") {
            Some(Self::TarBz2)
        } else if name.ends_with(".tar") {
            Some(Self::Tar)
        } else {
            None
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZ => "7z",
            Self::Rar => "rar",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarXz => "tar.xz",
            Self::TarBz2 => "tar.bz2",
        }
    }

    fn tar_flags(self) -> &'static [&'static str] {
        match self {
            Self::Zip | Self::SevenZ | Self::Rar | Self::Tar => &[],
            Self::TarGz => &["-z"],
            Self::TarXz => &["-J"],
            Self::TarBz2 => &["-j"],
        }
    }
}

pub fn archive_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archivo");
    let lower = name.to_ascii_lowercase();
    for suffix in [
        ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".tgz", ".txz", ".tbz2", ".zip", ".tar",
        ".7z", ".rar",
    ] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string()
}

#[derive(Clone, Debug, Default)]
pub struct ArchiveProgress {
    pub done: u64,
    pub total: u64,
    pub current: String,
}

pub type ProgressHandle = Arc<Mutex<ArchiveProgress>>;

pub fn progress_handle() -> ProgressHandle {
    Arc::new(Mutex::new(ArchiveProgress::default()))
}

fn set_progress(progress: &ProgressHandle, done: u64, total: u64, current: &str) {
    if let Ok(mut state) = progress.lock() {
        state.done = done;
        state.total = total;
        state.current = current.to_string();
    }
}

enum RunError {
    Spawn(std::io::Error),
    Failed(String),
}

fn command_error(prefix: &str, detail: &str) -> String {
    let detail = detail.trim();
    if detail.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}: {detail}")
    }
}

fn run_streaming(
    mut command: Command,
    progress: &ProgressHandle,
    total: u64,
    count_line: fn(&str) -> bool,
) -> Result<(), RunError> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Err(RunError::Spawn(error)),
    };
    let stderr_handle = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut buffer = String::new();
            let mut reader = BufReader::new(stderr);
            let _ = reader.read_to_string(&mut buffer);
            buffer
        })
    });
    let mut done = 0u64;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if count_line(&line) {
                done += 1;
                set_progress(progress, done, total.max(done), line.trim());
            }
        }
    }
    let status = child
        .wait()
        .map_err(|error| RunError::Failed(error.to_string()))?;
    let stderr = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if status.success() {
        set_progress(progress, total.max(done), total.max(done), "");
        Ok(())
    } else {
        Err(RunError::Failed(stderr))
    }
}

fn count_sources(sources: &[PathBuf]) -> u64 {
    let mut count = 0u64;
    let mut stack: Vec<PathBuf> = sources.to_vec();
    while let Some(path) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        count += 1;
        if meta.is_dir()
            && let Ok(reader) = fs::read_dir(&path)
        {
            for item in reader.flatten() {
                stack.push(item.path());
            }
        }
    }
    count
}

pub fn compress(
    dir: &Path,
    sources: &[PathBuf],
    format: ArchiveFormat,
    progress: &ProgressHandle,
) -> Result<PathBuf, String> {
    if sources.is_empty() {
        return Err("No hay nada que comprimir".into());
    }
    let original_dir = dir;
    let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let base = if sources.len() == 1 {
        archive_stem(&sources[0])
    } else {
        dir.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("archivo")
            .to_string()
    };
    let base = if base.is_empty() {
        "archivo".to_string()
    } else {
        base
    };
    let name = crate::ops::unique_name_ext(&dir, &format!("{base}.{}", format.extension()));
    let target = dir.join(&name);
    let total = count_sources(sources);
    set_progress(progress, 0, total, "");
    let rel_sources: Vec<PathBuf> = sources
        .iter()
        .map(|source| {
            source
                .strip_prefix(original_dir)
                .or_else(|_| source.strip_prefix(&dir))
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| {
                    source
                        .file_name()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| source.to_path_buf())
                })
        })
        .collect();
    let result = match format {
        ArchiveFormat::Zip => compress_zip_cli(&dir, &target, &rel_sources, progress, total),
        ArchiveFormat::SevenZ => compress_7z_cli(&dir, &target, &rel_sources, progress, total),
        ArchiveFormat::Rar => Err("No se puede crear un archivo RAR".into()),
        _ => compress_tar_cli(&dir, &target, &rel_sources, format, progress, total),
    };
    match result {
        Ok(()) => Ok(target),
        Err(error) => {
            let _ = fs::remove_file(&target);
            Err(error)
        }
    }
}

fn compress_zip_cli(
    dir: &Path,
    target: &Path,
    sources: &[PathBuf],
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("zip");
    command
        .current_dir(dir)
        .arg("-r")
        .arg("-y")
        .arg(target)
        .arg("--");
    for source in sources {
        command.arg(source);
    }
    match run_streaming(command, progress, total, |line| {
        line.contains("adding:") || line.contains("updating:")
    }) {
        Ok(()) => Ok(()),
        Err(RunError::Spawn(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            compress_zip_7z(dir, target, sources, progress, total)
        }
        Err(RunError::Spawn(error)) => Err(format!("zip: {error}")),
        Err(RunError::Failed(message)) => {
            Err(command_error("No se pudo comprimir en ZIP", &message))
        }
    }
}

fn compress_zip_7z(
    dir: &Path,
    target: &Path,
    sources: &[PathBuf],
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("7z");
    command
        .current_dir(dir)
        .arg("a")
        .arg("-tzip")
        .arg("-y")
        .arg("-snl")
        .arg(target)
        .arg("--");
    for source in sources {
        command.arg(source);
    }
    let output = command
        .output()
        .map_err(|error| format!("No se encontró «zip» ni «7z»: {error}"))?;
    if output.status.success() {
        set_progress(progress, total, total, "");
        Ok(())
    } else {
        Err(command_error(
            "No se pudo comprimir en ZIP",
            &String::from_utf8_lossy(&output.stderr),
        ))
    }
}

fn compress_7z_cli(
    dir: &Path,
    target: &Path,
    sources: &[PathBuf],
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("7z");
    command
        .current_dir(dir)
        .arg("a")
        .arg("-t7z")
        .arg("-y")
        .arg("-snl")
        .arg(target)
        .arg("--");
    for source in sources {
        command.arg(source);
    }
    let output = command
        .output()
        .map_err(|error| format!("No se encontró «7z»: {error}"))?;
    if output.status.success() {
        set_progress(progress, total, total, "");
        Ok(())
    } else {
        Err(command_error(
            "No se pudo comprimir en 7z",
            &String::from_utf8_lossy(&output.stderr),
        ))
    }
}

fn compress_tar_cli(
    dir: &Path,
    target: &Path,
    sources: &[PathBuf],
    format: ArchiveFormat,
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("tar");
    command
        .current_dir(dir)
        .arg("-c")
        .args(format.tar_flags())
        .arg("-v")
        .arg("-f")
        .arg(target)
        .arg("-C")
        .arg(dir)
        .arg("--");
    for source in sources {
        command.arg(source);
    }
    match run_streaming(command, progress, total, |line| !line.trim().is_empty()) {
        Ok(()) => Ok(()),
        Err(RunError::Spawn(error)) => Err(format!("tar: {error}")),
        Err(RunError::Failed(message)) => {
            Err(command_error("No se pudo comprimir el archivo", &message))
        }
    }
}

pub fn is_safe_entry_path(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') {
        return false;
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return false;
    }
    !name.split(['/', '\\']).any(|part| part == "..")
}

fn list_entries(archive: &Path, format: ArchiveFormat) -> Result<Vec<String>, String> {
    if matches!(format, ArchiveFormat::SevenZ | ArchiveFormat::Rar) {
        return list_entries_7z(archive);
    }
    let mut command = match format {
        ArchiveFormat::Zip => {
            let mut command = Command::new("unzip");
            command.arg("-Z1").arg(archive);
            command
        }
        _ => {
            let mut command = Command::new("tar");
            command
                .arg("-t")
                .args(format.tar_flags())
                .arg("-f")
                .arg(archive);
            command
        }
    };
    let output = command
        .output()
        .map_err(|error| format!("No se pudo leer el archivo: {error}"))?;
    if !output.status.success() {
        return Err(command_error(
            "No se pudo leer el archivo",
            &String::from_utf8_lossy(&output.stderr),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn list_entries_7z(archive: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("7z")
        .arg("l")
        .arg("-slt")
        .arg(archive)
        .output()
        .map_err(|error| format!("No se encontró «7z»: {error}"))?;
    if !output.status.success() {
        return Err(command_error(
            "No se pudo leer el archivo",
            &String::from_utf8_lossy(&output.stderr),
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    let mut in_entries = false;
    for line in text.lines() {
        if line.trim() == "----------" {
            in_entries = true;
            continue;
        }
        if !in_entries {
            continue;
        }
        if let Some(path) = line.strip_prefix("Path = ") {
            let path = path.trim();
            if !path.is_empty() {
                entries.push(path.to_string());
            }
        }
    }
    Ok(entries)
}

pub fn extract(
    archive: &Path,
    dest: &Path,
    overwrite: bool,
    progress: &ProgressHandle,
) -> Result<Vec<String>, String> {
    let format = ArchiveFormat::from_path(archive)
        .ok_or_else(|| "Formato de archivo no compatible".to_string())?;
    if !archive.is_file() {
        return Err(format!("No se encontró el archivo: {}", archive.display()));
    }
    let archive = fs::canonicalize(archive).unwrap_or_else(|_| archive.to_path_buf());
    let dest = fs::canonicalize(dest).unwrap_or_else(|_| dest.to_path_buf());
    let entries = list_entries(&archive, format)?;
    if entries.iter().any(|entry| !is_safe_entry_path(entry)) {
        return Err("El archivo contiene rutas no seguras".into());
    }
    let total = entries.len() as u64;
    set_progress(progress, 0, total, "");
    fs::create_dir_all(&dest)
        .map_err(|error| format!("No se pudo crear la carpeta de destino: {error}"))?;
    match format {
        ArchiveFormat::Zip => extract_zip_cli(&archive, &dest, overwrite, progress, total)?,
        ArchiveFormat::SevenZ | ArchiveFormat::Rar => {
            extract_7z_cli(&archive, &dest, overwrite, progress, total)?
        }
        _ => extract_tar_cli(&archive, &dest, format, overwrite, progress, total)?,
    }
    Ok(entries)
}

fn single_root_dir(entries: &[String]) -> Option<String> {
    let mut root: Option<String> = None;
    for entry in entries {
        let normalized = entry.strip_prefix("./").unwrap_or(entry);
        let first = normalized.split('/').next()?;
        if first.is_empty() || first == "." || first == ".." {
            return None;
        }
        match &root {
            Some(existing) if existing != first => return None,
            Some(_) => {}
            None => root = Some(first.to_string()),
        }
    }
    root
}

fn extract_zip_cli(
    archive: &Path,
    dest: &Path,
    overwrite: bool,
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("unzip");
    command
        .arg(if overwrite { "-o" } else { "-n" })
        .arg(archive)
        .arg("-d")
        .arg(dest);
    match run_streaming(command, progress, total, |line| {
        let trimmed = line.trim_start();
        trimmed.len() < line.len()
            && (trimmed.starts_with("inflating:")
                || trimmed.starts_with("creating:")
                || trimmed.starts_with("extracting:")
                || trimmed.starts_with("linking:")
                || trimmed.starts_with("copying:"))
    }) {
        Ok(()) => Ok(()),
        Err(RunError::Spawn(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            extract_zip_7z(archive, dest, overwrite, progress, total)
        }
        Err(RunError::Spawn(error)) => Err(format!("unzip: {error}")),
        Err(RunError::Failed(message)) => {
            Err(command_error("No se pudo extraer el archivo ZIP", &message))
        }
    }
}

fn extract_zip_7z(
    archive: &Path,
    dest: &Path,
    overwrite: bool,
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("7z");
    command
        .arg("x")
        .arg(if overwrite { "-y" } else { "-aos" })
        .arg(format!("-o{}", dest.display()))
        .arg(archive);
    let output = command
        .output()
        .map_err(|error| format!("No se encontró «unzip» ni «7z»: {error}"))?;
    if output.status.success() {
        set_progress(progress, total, total, "");
        Ok(())
    } else {
        Err(command_error(
            "No se pudo extraer el archivo ZIP",
            &String::from_utf8_lossy(&output.stderr),
        ))
    }
}

fn extract_7z_cli(
    archive: &Path,
    dest: &Path,
    overwrite: bool,
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("7z");
    command
        .arg("x")
        .arg(if overwrite { "-y" } else { "-aos" })
        .arg(format!("-o{}", dest.display()))
        .arg(archive);
    let output = command
        .output()
        .map_err(|error| format!("No se encontró «7z»: {error}"))?;
    if output.status.success() {
        set_progress(progress, total, total, "");
        Ok(())
    } else {
        Err(command_error(
            "No se pudo extraer el archivo",
            &String::from_utf8_lossy(&output.stderr),
        ))
    }
}

fn extract_tar_cli(
    archive: &Path,
    dest: &Path,
    format: ArchiveFormat,
    overwrite: bool,
    progress: &ProgressHandle,
    total: u64,
) -> Result<(), String> {
    let mut command = Command::new("tar");
    command
        .arg("-x")
        .args(format.tar_flags())
        .arg("-v")
        .arg("-f")
        .arg(archive)
        .arg("-C")
        .arg(dest);
    if !overwrite {
        command.arg("--skip-old-files");
    }
    match run_streaming(command, progress, total, |line| !line.trim().is_empty()) {
        Ok(()) => Ok(()),
        Err(RunError::Spawn(error)) => Err(format!("tar: {error}")),
        Err(RunError::Failed(message)) => {
            Err(command_error("No se pudo extraer el archivo", &message))
        }
    }
}

pub fn extract_all(archive: &Path, progress: &ProgressHandle) -> Result<PathBuf, String> {
    let parent = archive
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = archive_stem(archive);
    let name = crate::ops::unique_name(&parent, &stem);
    let dest = parent.join(name);
    fs::create_dir(&dest).map_err(|error| format!("No se pudo crear la carpeta: {error}"))?;
    let entries = match extract(archive, &dest, true, progress) {
        Ok(entries) => entries,
        Err(error) => {
            let _ = fs::remove_dir_all(&dest);
            return Err(error);
        }
    };
    if let Some(root) = single_root_dir(&entries) {
        let nested = dest.join(&root);
        let nested_is_dir = fs::symlink_metadata(&nested).is_ok_and(|meta| meta.is_dir());
        if nested_is_dir && fs::symlink_metadata(nested.join(&root)).is_err() {
            let children: Vec<PathBuf> = match fs::read_dir(&nested) {
                Ok(reader) => reader.flatten().map(|item| item.path()).collect(),
                Err(error) => {
                    let _ = fs::remove_dir_all(&dest);
                    return Err(format!("No se pudo leer la carpeta extraída: {error}"));
                }
            };
            for child in children {
                let Some(name) = child.file_name() else {
                    continue;
                };
                if let Err(error) = fs::rename(&child, dest.join(name)) {
                    let _ = fs::remove_dir_all(&dest);
                    return Err(format!("No se pudo mover el contenido extraído: {error}"));
                }
            }
            let _ = fs::remove_dir(&nested);
        }
    }
    Ok(dest)
}

pub fn extract_here(archive: &Path, progress: &ProgressHandle) -> Result<PathBuf, String> {
    let parent = archive
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    extract(archive, &parent, false, progress)?;
    Ok(parent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-archive-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn has_tool(name: &str) -> bool {
        let flag = if name == "tar" { "--version" } else { "-v" };
        let available = Command::new(name)
            .arg(flag)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok();
        if !available && std::env::var_os("CI").is_some() {
            panic!("herramienta requerida no instalada en CI: {name}");
        }
        available
    }

    #[test]
    fn detects_formats_and_stems() {
        assert_eq!(
            ArchiveFormat::from_path(Path::new("/a/foto.ZIP")),
            Some(ArchiveFormat::Zip)
        );
        assert_eq!(
            ArchiveFormat::from_path(Path::new("/a/backup.tar.gz")),
            Some(ArchiveFormat::TarGz)
        );
        assert_eq!(
            ArchiveFormat::from_path(Path::new("/a/backup.tgz")),
            Some(ArchiveFormat::TarGz)
        );
        assert_eq!(
            ArchiveFormat::from_path(Path::new("/a/backup.tar.xz")),
            Some(ArchiveFormat::TarXz)
        );
        assert_eq!(
            ArchiveFormat::from_path(Path::new("/a/backup.tar.bz2")),
            Some(ArchiveFormat::TarBz2)
        );
        assert_eq!(
            ArchiveFormat::from_path(Path::new("/a/backup.tar")),
            Some(ArchiveFormat::Tar)
        );
        assert_eq!(ArchiveFormat::from_path(Path::new("/a/nota.txt")), None);
        assert_eq!(archive_stem(Path::new("/a/backup.tar.gz")), "backup");
        assert_eq!(archive_stem(Path::new("/a/foto.png")), "foto");
        assert_eq!(archive_stem(Path::new("/a/.oculto")), ".oculto");
        assert_eq!(ArchiveFormat::Zip.extension(), "zip");
        assert_eq!(ArchiveFormat::TarGz.extension(), "tar.gz");
    }

    #[test]
    fn detects_single_root_folder() {
        let entries = vec![
            "src/".to_string(),
            "src/a.txt".to_string(),
            "src/sub/b.txt".to_string(),
        ];
        assert_eq!(single_root_dir(&entries), Some("src".to_string()));
        let mixed = vec!["src/a.txt".to_string(), "otro/b.txt".to_string()];
        assert_eq!(single_root_dir(&mixed), None);
        let flat = vec!["a.txt".to_string(), "b.txt".to_string()];
        assert_eq!(single_root_dir(&flat), None);
        let prefixed = vec!["./src/".to_string(), "./src/a.txt".to_string()];
        assert_eq!(single_root_dir(&prefixed), Some("src".to_string()));
    }

    #[test]
    fn rejects_unsafe_entry_paths() {
        assert!(is_safe_entry_path("carpeta/archivo.txt"));
        assert!(is_safe_entry_path("./carpeta/archivo.txt"));
        assert!(!is_safe_entry_path("/etc/passwd"));
        assert!(!is_safe_entry_path("\\windows\\system32"));
        assert!(!is_safe_entry_path("../fuera.txt"));
        assert!(!is_safe_entry_path("a/../../fuera.txt"));
        assert!(!is_safe_entry_path("a\\..\\fuera.txt"));
        assert!(!is_safe_entry_path("C:/Windows/win.ini"));
        assert!(!is_safe_entry_path(""));
    }

    #[test]
    fn zip_roundtrip_with_progress_and_conflict_names() {
        if !has_tool("zip") || !has_tool("unzip") {
            return;
        }
        let dir = temp_dir("zip");
        let src = dir.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"hola").unwrap();
        fs::write(src.join("sub/b.txt"), b"mundo").unwrap();
        let progress = progress_handle();
        let archive = compress(
            &dir,
            std::slice::from_ref(&src),
            ArchiveFormat::Zip,
            &progress,
        )
        .unwrap();
        assert_eq!(archive.file_name().unwrap(), "src.zip");
        let state = progress.lock().unwrap().clone();
        assert_eq!(state.total, 4);
        assert_eq!(state.done, 4);

        fs::remove_dir_all(&src).unwrap();
        let extracted = extract_all(&archive, &progress).unwrap();
        assert_eq!(extracted.file_name().unwrap(), "src");
        assert_eq!(fs::read(extracted.join("a.txt")).unwrap(), b"hola");
        assert_eq!(fs::read(extracted.join("sub/b.txt")).unwrap(), b"mundo");

        let extracted_again = extract_all(&archive, &progress).unwrap();
        assert_eq!(extracted_again.file_name().unwrap(), "src (2)");

        fs::remove_dir_all(&src).unwrap();
        let here = extract_here(&archive, &progress).unwrap();
        assert_eq!(here, dir);
        assert_eq!(fs::read(dir.join("src/a.txt")).unwrap(), b"hola");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tar_gz_roundtrip() {
        if !has_tool("tar") {
            return;
        }
        let dir = temp_dir("targz");
        let file = dir.join("nota.txt");
        fs::write(&file, b"contenido").unwrap();
        let progress = progress_handle();
        let archive = compress(
            &dir,
            std::slice::from_ref(&file),
            ArchiveFormat::TarGz,
            &progress,
        )
        .unwrap();
        assert_eq!(archive.file_name().unwrap(), "nota.tar.gz");
        assert_eq!(progress.lock().unwrap().total, 1);
        fs::remove_file(&file).unwrap();
        let extracted = extract_all(&archive, &progress).unwrap();
        assert_eq!(extracted.file_name().unwrap(), "nota");
        assert_eq!(fs::read(extracted.join("nota.txt")).unwrap(), b"contenido");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn seven_z_roundtrip_and_flat_root_entries() {
        if !has_tool("7z") {
            return;
        }
        let dir = temp_dir("sevenz");
        let src = dir.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"hola").unwrap();
        fs::write(src.join("sub/b.txt"), b"mundo").unwrap();
        let progress = progress_handle();
        let archive = compress(
            &dir,
            std::slice::from_ref(&src),
            ArchiveFormat::SevenZ,
            &progress,
        )
        .unwrap();
        assert_eq!(archive.file_name().unwrap(), "src.7z");
        assert_eq!(
            ArchiveFormat::from_path(&archive),
            Some(ArchiveFormat::SevenZ)
        );
        fs::remove_dir_all(&src).unwrap();
        let extracted = extract_all(&archive, &progress).unwrap();
        assert_eq!(extracted.file_name().unwrap(), "src");
        assert_eq!(fs::read(extracted.join("a.txt")).unwrap(), b"hola");
        assert_eq!(fs::read(extracted.join("sub/b.txt")).unwrap(), b"mundo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors_on_missing_or_unsupported_archive() {
        let dir = temp_dir("errors");
        let progress = progress_handle();
        let missing = dir.join("no.zip");
        assert!(extract_all(&missing, &progress).is_err());
        let txt = dir.join("nota.txt");
        fs::write(&txt, b"x").unwrap();
        assert!(extract_all(&txt, &progress).is_err());
        assert!(compress(&dir, &[], ArchiveFormat::Zip, &progress).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn extract_all_does_not_flatten_a_symlink_root() {
        if !has_tool("tar") {
            return;
        }
        use std::os::unix::fs::symlink;
        let dir = temp_dir("symlink-root");
        let outside = dir.join("fuera");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("x.txt"), b"importante").unwrap();
        let staging = dir.join("in");
        fs::create_dir_all(&staging).unwrap();
        symlink(&outside, staging.join("src")).unwrap();
        let archive = dir.join("caso.tar.gz");
        let status = Command::new("tar")
            .arg("-C")
            .arg(&staging)
            .arg("-czf")
            .arg(&archive)
            .arg("src")
            .status()
            .unwrap();
        assert!(status.success());
        let progress = progress_handle();
        let extracted = extract_all(&archive, &progress).unwrap();
        assert_eq!(fs::read(outside.join("x.txt")).unwrap(), b"importante");
        assert!(!extracted.join("x.txt").exists());
        assert!(fs::symlink_metadata(extracted.join("src")).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compress_uses_relative_paths_and_keeps_symlinks() {
        if !has_tool("zip") || !has_tool("unzip") {
            return;
        }
        use std::os::unix::fs::symlink;
        let dir = temp_dir("zip-links");
        let data = dir.join("data");
        let secret = dir.join("secret");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&secret).unwrap();
        fs::write(data.join("a.txt"), b"hola").unwrap();
        fs::write(secret.join("s.txt"), b"privado").unwrap();
        symlink(&secret, data.join("link")).unwrap();
        let alias = dir.join("alias");
        symlink(&data, &alias).unwrap();
        let progress = progress_handle();
        let archive = compress(
            &alias,
            &[alias.join("a.txt")],
            ArchiveFormat::Zip,
            &progress,
        )
        .unwrap();
        let output = Command::new("unzip")
            .arg("-Z1")
            .arg(&archive)
            .output()
            .unwrap();
        let names = String::from_utf8_lossy(&output.stdout);
        assert!(names.lines().any(|line| line == "a.txt"), "{names}");
        assert!(!names.contains("tmp/"), "{names}");

        let archive2 = compress(
            &dir,
            std::slice::from_ref(&data),
            ArchiveFormat::Zip,
            &progress,
        )
        .unwrap();
        let output = Command::new("unzip")
            .arg("-Z1")
            .arg(&archive2)
            .output()
            .unwrap();
        let names = String::from_utf8_lossy(&output.stdout);
        assert!(names.lines().any(|line| line == "data/link"), "{names}");
        assert!(!names.contains("s.txt"), "{names}");
        let _ = fs::remove_dir_all(&dir);
    }
}
