use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn unique_name(dir: &Path, base: &str) -> String {
    if !dir.join(base).exists() {
        return base.to_string();
    }
    for n in 2..10_000 {
        let candidate = format!("{base} ({n})");
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{base} ({})", std::process::id())
}

pub fn copy_name(dir: &Path, name: &str, is_dir: bool) -> String {
    let make = |suffix: &str| {
        if is_dir {
            format!("{name} - Copia{suffix}")
        } else {
            let path = Path::new(name);
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
            match path.extension().and_then(|s| s.to_str()) {
                Some(ext) => format!("{stem} - Copia{suffix}.{ext}"),
                None => format!("{stem} - Copia{suffix}"),
            }
        }
    };
    let first = make("");
    if !dir.join(&first).exists() {
        return first;
    }
    for n in 2..10_000 {
        let candidate = make(&format!(" ({n})"));
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    first
}

pub fn new_folder(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name(dir, "Nueva carpeta");
    let path = dir.join(name);
    fs::create_dir(&path).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    Ok(path)
}

pub fn new_text_file(dir: &Path) -> Result<PathBuf, String> {
    let name = unique_name(dir, "Nuevo documento de texto.txt");
    let path = dir.join(name);
    fs::write(&path, b"").map_err(|e| format!("No se pudo crear el documento: {e}"))?;
    Ok(path)
}

pub fn compress_zip(dir: &Path, sources: &[PathBuf]) -> Result<PathBuf, String> {
    if sources.is_empty() {
        return Err("No hay nada que comprimir".into());
    }
    let base = if sources.len() == 1 {
        sources[0]
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("archivo")
            .to_string()
    } else {
        dir.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("archivo")
            .to_string()
    };
    let name = unique_name(dir, &format!("{base}.zip"));
    let target = dir.join(&name);
    let mut command = Command::new("zip");
    command.arg("-r").arg("-q").arg(&target).arg("--");
    for source in sources {
        command.arg(source.strip_prefix(dir).unwrap_or(source));
    }
    let output = command
        .current_dir(dir)
        .output()
        .map_err(|e| format!("zip: {e}"))?;
    if output.status.success() {
        Ok(target)
    } else {
        let _ = fs::remove_file(&target);
        Err("No se pudo comprimir en ZIP".into())
    }
}

pub fn extract_zip(archive: &Path) -> Result<PathBuf, String> {
    let parent = archive
        .parent()
        .ok_or_else(|| "La ruta no tiene carpeta padre".to_string())?;
    let stem = archive
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("archivo");
    let name = unique_name(parent, stem);
    let dest = parent.join(name);
    fs::create_dir(&dest).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    let output = Command::new("unzip")
        .arg("-q")
        .arg("-o")
        .arg(archive)
        .arg("-d")
        .arg(&dest)
        .output()
        .map_err(|e| format!("unzip: {e}"))?;
    if output.status.success() {
        Ok(dest)
    } else {
        let _ = fs::remove_dir_all(&dest);
        Err("No se pudo extraer el archivo ZIP".into())
    }
}

pub fn empty_trash() -> Result<(), String> {
    let status = Command::new("gio")
        .args(["trash", "--empty"])
        .status()
        .map_err(|e| format!("gio: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("No se pudo vaciar la papelera".into())
    }
}

pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err("El nombre no puede estar vacío".into());
    }
    if new_name.contains('/') || new_name == "." || new_name == ".." {
        return Err("Nombre no válido".into());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "La ruta no tiene carpeta padre".to_string())?;
    let target = parent.join(new_name);
    if target == path {
        return Ok(target);
    }
    if target.exists() {
        return Err(format!("Ya existe un elemento llamado «{new_name}»"));
    }
    fs::rename(path, &target).map_err(|e| format!("No se pudo renombrar: {e}"))?;
    Ok(target)
}

pub fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else if meta.file_type().is_symlink() {
        let target = fs::read_link(src).map_err(|e| format!("{}: {e}", src.display()))?;
        std::os::unix::fs::symlink(&target, dst).map_err(|e| format!("{}: {e}", dst.display()))
    } else {
        fs::copy(src, dst).map_err(|e| format!("{}: {e}", src.display()))?;
        Ok(())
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

pub fn copy_into(sources: &[PathBuf], dest_dir: &Path, cut: bool) -> Result<usize, String> {
    let mut done = 0;
    for src in sources {
        if !src.exists() {
            continue;
        }
        if dest_dir.starts_with(src) {
            return Err("No se puede copiar una carpeta dentro de sí misma".into());
        }
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archivo")
            .to_string();
        let is_dir = src.is_dir();
        let target = if dest_dir.join(&name).exists() {
            dest_dir.join(copy_name(dest_dir, &name, is_dir))
        } else {
            dest_dir.join(&name)
        };
        if cut {
            move_path(src, &target)?;
        } else {
            copy_recursive(src, &target)?;
        }
        done += 1;
    }
    Ok(done)
}

pub fn trash(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let status = Command::new("gio")
        .arg("trash")
        .arg("-f")
        .arg("--")
        .args(paths)
        .status()
        .map_err(|e| format!("gio: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("No se pudo mover a la papelera".into())
    }
}

pub fn open_with_default(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No se pudo abrir: {e}"))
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
    fn unique_names_increment() {
        let dir = temp_dir("unique");
        assert_eq!(unique_name(&dir, "Nueva carpeta"), "Nueva carpeta");
        fs::create_dir(dir.join("Nueva carpeta")).unwrap();
        assert_eq!(unique_name(&dir, "Nueva carpeta"), "Nueva carpeta (2)");
        fs::create_dir(dir.join("Nueva carpeta (2)")).unwrap();
        assert_eq!(unique_name(&dir, "Nueva carpeta"), "Nueva carpeta (3)");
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
        if Command::new("zip").arg("-v").output().is_err()
            || Command::new("unzip").arg("-v").output().is_err()
        {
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
}
